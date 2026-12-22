#include "rapfi_ios_bridge.h"

#include "command/command.h"
#include "config.h"
#include "core/types.h"
#include "game/board.h"
#include "search/hashtable.h"
#include "search/searcher.h"
#include "search/searchthread.h"

#include <algorithm>
#include <atomic>
#include <cstring>
#include <filesystem>
#include <mutex>
#include <string>

namespace Config {
const std::string InternalConfig;
}  // namespace Config

namespace {

std::mutex       g_api_mutex;
std::atomic_bool g_initialized {false};
int32_t          g_active_threads = 2;

Rule map_rule(int32_t rule_id)
{
    switch (rule_id) {
    case 1: return Rule::STANDARD;
    case 4: return Rule::RENJU;
    default: return Rule::FREESTYLE;
    }
}

}  // namespace

extern "C" {

int32_t rapfi_ios_init(const char *weights_dir, int32_t threads, int32_t hash_mb)
{
    std::lock_guard<std::mutex> lock(g_api_mutex);
    if (!weights_dir || weights_dir[0] == '\0')
        return 0;

    try {
        std::filesystem::path dir(weights_dir);
        Command::CommandLine::binaryDirectory = dir;
        Command::configPath                   = dir / "config.toml";
        Command::allowInternalConfig          = false;

        if (!Command::loadConfig()) {
            g_initialized.store(false);
            return 0;
        }

        // Keep stdout clean on iOS (no console spam)
        Config::MessageMode = MsgMode::NONE;

        int32_t t        = std::clamp(threads, 1, 8);
        g_active_threads = t;
        Search::Threads.setNumThreads(static_cast<size_t>(t));

        size_t mem_kb = static_cast<size_t>(std::clamp(hash_mb, 32, 512)) * 1024;
        if (Search::Threads.searcher())
            Search::Threads.searcher()->setMemoryLimit(mem_kb);

        g_initialized.store(true);
        return 1;
    }
    catch (...) {
        g_initialized.store(false);
        return 0;
    }
}

int32_t rapfi_ios_is_ready(void)
{
    return g_initialized.load(std::memory_order_acquire) ? 1 : 0;
}

int32_t rapfi_ios_search(const int32_t     *moves_xy,
                         int32_t            move_count,
                         int32_t            rule_id,
                         int32_t            turn_time_ms,
                         int32_t            threads,
                         RapfiSearchResult *out_result)
{
    if (!out_result)
        return 0;
    std::memset(out_result, 0, sizeof(RapfiSearchResult));

    std::lock_guard<std::mutex> lock(g_api_mutex);
    if (!g_initialized.load(std::memory_order_acquire))
        return 0;

    try {
        constexpr int BOARD_SIZE = 15;
        Rule          rule       = map_rule(rule_id);
        Search::SearchOptions options;
        options.rule = {rule, GameRule::FREEOPEN};
        options.setTimeControl(std::clamp(turn_time_ms, 80, 30000), 0);
        options.timeLeft    = 0;
        options.multiPV     = 1;
        options.infoMode    = Search::SearchOptions::INFO_NONE;
        options.pondering   = false;
        options.balanceMode = Search::SearchOptions::BALANCE_NONE;

        int32_t t = std::clamp(threads, 1, 8);
        if (t != g_active_threads) {
            g_active_threads = t;
            Search::Threads.setNumThreads(static_cast<size_t>(t));
        }

        Board board(BOARD_SIZE, Config::DefaultCandidateRange);
        board.newGame(rule);

        if (moves_xy && move_count > 0) {
            int32_t limit = std::min<int32_t>(move_count, BOARD_SIZE * BOARD_SIZE);
            for (int32_t i = 0; i < limit; ++i) {
                int32_t x = moves_xy[i * 2];
                int32_t y = moves_xy[i * 2 + 1];
                if (x < 0 || x >= BOARD_SIZE || y < 0 || y >= BOARD_SIZE)
                    continue;
                Pos p(x, y);
                if (board.isLegal(p))
                    board.move(rule, p);
            }
        }

        // Empty board -> Tengen immediately
        if (board.ply() == 0) {
            out_result->ok         = 1;
            out_result->best_x     = 7;
            out_result->best_y     = 7;
            out_result->eval       = 35;
            out_result->mate_plies = 0;
            out_result->winrate    = 0.54f;
            out_result->depth      = 1;
            out_result->seldepth   = 1;
            out_result->nodes      = 1;
            out_result->pv_len     = 1;
            out_result->pv_x[0]    = 7;
            out_result->pv_y[0]    = 7;
            return 1;
        }

        Search::Threads.startThinking(board, options, false, nullptr);
        Search::Threads.waitForIdle();

        auto *mainTh = Search::Threads.main();
        if (!mainTh)
            return 0;

        Pos best = mainTh->bestMove;
        if (!board.isInBoard(best)) {
            if (!mainTh->rootMoves.empty() && !mainTh->rootMoves[0].pv.empty())
                best = mainTh->rootMoves[0].pv[0];
            else
                return 0;
        }

        out_result->ok       = 1;
        out_result->best_x   = best.x();
        out_result->best_y   = best.y();
        out_result->nodes    = Search::Threads.nodesSearched();
        out_result->seldepth = static_cast<uint32_t>(std::max(mainTh->selDepth, 1));

        if (!mainTh->rootMoves.empty()) {
            const auto &rm      = mainTh->rootMoves[0];
            Value       v       = rm.value;
            out_result->eval    = static_cast<int32_t>(v);
            out_result->winrate = Config::valueToWinRate(v);
            out_result->depth   = static_cast<uint32_t>(std::max(rm.selDepth, 1));
            out_result->seldepth = static_cast<uint32_t>(std::max(rm.selDepth, mainTh->selDepth));

            if (v >= VALUE_MATE_IN_MAX_PLY) {
                out_result->mate_plies = std::max(1, int(VALUE_MATE - v));
            }
            else if (v <= VALUE_MATED_IN_MAX_PLY) {
                out_result->mate_plies = -std::max(1, int(VALUE_MATE + v));
            }

            uint32_t pv_n = static_cast<uint32_t>(std::min<size_t>(rm.pv.size(), 16));
            out_result->pv_len = pv_n;
            for (uint32_t i = 0; i < pv_n; ++i) {
                out_result->pv_x[i] = rm.pv[i].x();
                out_result->pv_y[i] = rm.pv[i].y();
            }
        }
        else {
            out_result->winrate = 0.5f;
            out_result->depth   = 1;
            out_result->pv_len  = 1;
            out_result->pv_x[0] = best.x();
            out_result->pv_y[0] = best.y();
        }

        return 1;
    }
    catch (...) {
        return 0;
    }
}

void rapfi_ios_stop(void)
{
    if (g_initialized.load(std::memory_order_acquire))
        Search::Threads.stopThinking();
}

void rapfi_ios_shutdown(void)
{
    std::lock_guard<std::mutex> lock(g_api_mutex);
    if (g_initialized.exchange(false)) {
        Search::Threads.stopThinking();
        Search::Threads.waitForIdle();
        Search::Threads.setNumThreads(0);
    }
}

}  // extern "C"
