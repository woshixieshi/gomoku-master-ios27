#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Search result returned by the in-process Rapfi NNUE engine.
typedef struct RapfiSearchResult {
    int32_t ok;               ///< 1 if valid move returned, 0 on error
    int32_t best_x;           ///< Best move X column (0..14)
    int32_t best_y;           ///< Best move Y row (0..14)
    int32_t eval;             ///< Raw Rapfi Value (or +/-30000 - ply for mate)
    int32_t mate_plies;       ///< >0 winning mate in N plies, <0 losing mate, 0 normal eval
    float   winrate;          ///< Side-to-move winrate in [0.0, 1.0]
    uint32_t depth;           ///< Reached main search depth
    uint32_t seldepth;        ///< Reached selective depth
    uint64_t nodes;           ///< Total nodes searched
    uint32_t pv_len;          ///< Number of moves populated in pv_x/pv_y
    int32_t pv_x[16];         ///< Principal variation X coordinates
    int32_t pv_y[16];         ///< Principal variation Y coordinates
} RapfiSearchResult;

/// Initialize Rapfi NNUE engine from a directory containing config.toml, model210901.bin,
/// and mix9svq*.bin.lz4 weights. Returns 1 on success, 0 on failure.
int32_t rapfi_ios_init(const char *weights_dir, int32_t threads, int32_t hash_mb);

/// Returns 1 if Rapfi NNUE is initialized and ready.
int32_t rapfi_ios_is_ready(void);

/// Run a synchronous in-process search on a 15x15 board.
/// `moves_xy`: interleaved move sequence `[x0, y0, x1, y1, ...]` starting with Black, alternating B/W.
/// `move_count`: number of moves (pairs) in `moves_xy`.
/// `rule_id`: 0 = Freestyle, 1 = Standard, 4 = Renju.
/// `turn_time_ms`: time budget in milliseconds.
int32_t rapfi_ios_search(const int32_t *moves_xy,
                         int32_t        move_count,
                         int32_t        rule_id,
                         int32_t        turn_time_ms,
                         int32_t        threads,
                         RapfiSearchResult *out_result);

/// Immediately interrupt any active in-process Rapfi search.
void rapfi_ios_stop(void);

/// Shutdown Rapfi worker threads cleanly.
void rapfi_ios_shutdown(void);

#ifdef __cplusplus
}
#endif
