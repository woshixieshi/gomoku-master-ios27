#include "rapfi_ios_bridge.h"

#include <cstdio>
#include <cstdlib>

int main(int argc, char **argv)
{
    const char *weights_dir = argc > 1 ? argv[1] : "/home/antigravity/gomoku-master/engines/rapfi";
    if (!rapfi_ios_init(weights_dir, 4, 128)) {
        std::fprintf(stderr, "FAIL: rapfi_ios_init failed for %s\n", weights_dir);
        return 1;
    }
    std::printf("OK: rapfi_ios_init succeeded (ready=%d)\n", rapfi_ios_is_ready());

    // Position: Black at (7,7), White at (7,8), Black at (8,7), White at (6,6), Black at (8,8) -> White to move
    int32_t moves[] = {7, 7, 7, 8, 8, 7, 6, 6, 8, 8};
    RapfiSearchResult res {};
    if (!rapfi_ios_search(moves, 5, 0, 350, 4, &res) || !res.ok) {
        std::fprintf(stderr, "FAIL: rapfi_ios_search failed\n");
        return 2;
    }
    std::printf("OK: best=(%d,%d) eval=%d mate=%d wr=%.1f%% depth=%u seldepth=%u nodes=%llu pv_len=%u\n",
                res.best_x,
                res.best_y,
                res.eval,
                res.mate_plies,
                res.winrate * 100.0f,
                res.depth,
                res.seldepth,
                (unsigned long long)res.nodes,
                res.pv_len);

    // Tactical immediate win: Black has 4 in a row (7,7)-(10,7) -> must play (6,7) or (11,7)
    int32_t win_moves[] = {7, 7, 7, 8, 8, 7, 8, 8, 9, 7, 9, 8, 10, 7, 3, 3};
    RapfiSearchResult wres {};
    if (!rapfi_ios_search(win_moves, 8, 0, 300, 4, &wres) || !wres.ok) {
        std::fprintf(stderr, "FAIL: win search failed\n");
        return 3;
    }
    std::printf("OK: tactical win=(%d,%d) mate=%d wr=%.1f%%\n",
                wres.best_x, wres.best_y, wres.mate_plies, wres.winrate * 100.0f);
    if (!((wres.best_x == 6 && wres.best_y == 7) || (wres.best_x == 11 && wres.best_y == 7))) {
        std::fprintf(stderr, "FAIL: unexpected tactical move (%d,%d)\n", wres.best_x, wres.best_y);
        return 4;
    }

    rapfi_ios_shutdown();
    std::printf("ALL RAPFI IN-PROCESS BRIDGE TESTS PASSED!\n");
    return 0;
}
