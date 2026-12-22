#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Opaque vision context holding locked grid geometry and multi-frame anti-flicker debouncer.
typedef struct GomokuVisionCtx GomokuVisionCtx;

/// Result of processing one BGRA8 screen frame from iOS 27 ScreenCaptureKit (CVPixelBuffer).
typedef struct GomokuVisionFrameResult {
    int32_t  locked;          ///< 1 if 15x15 board is locked, 0 if still scanning
    int32_t  board_changed;   ///< 1 if stabilized board state changed on this frame
    float    confidence;      ///< Lock confidence in [0.0, 1.0]
    float    origin_x;        ///< Intersection (0,0) X in input image pixels
    float    origin_y;        ///< Intersection (0,0) Y in input image pixels
    float    step_x;          ///< Horizontal grid pitch in pixels
    float    step_y;          ///< Vertical grid pitch in pixels
    uint8_t  cells[225];      ///< Stabilized 15x15 cells: 0=Empty, 1=Black, 2=White
    int32_t  black_count;     ///< Number of black stones
    int32_t  white_count;     ///< Number of white stones
    int32_t  side_to_move;    ///< 1=Black, 2=White
    int32_t  last_move_x;     ///< Newly detected move X (0..14), or -1 if none/reset
    int32_t  last_move_y;     ///< Newly detected move Y (0..14), or -1 if none/reset
    int32_t  winner;          ///< 0=Ongoing, 1=Black win, 2=White win, 3=Draw
    uint8_t  bg_r;            ///< Estimated board background RGB
    uint8_t  bg_g;
    uint8_t  bg_b;
    uint8_t  _pad;
    int32_t  ordered_count;   ///< Number of alternating Black/White moves in ordered_xy
    int32_t  ordered_xy[450]; ///< Alternating move sequence [x0,y0, x1,y1, ...] for Rapfi
} GomokuVisionFrameResult;

/// Search result returned by the built-in pure-Rust VCF+PVS fallback AI engine.
typedef struct GomokuBuiltinResult {
    int32_t  ok;
    int32_t  best_x;
    int32_t  best_y;
    int32_t  eval_cp;
    int32_t  mate_plies;      ///< >0 win in N, <0 loss in N, 0 normal
    float    winrate;         ///< Side-to-move winrate [0.0, 1.0]
    uint32_t depth;
    uint64_t nodes;
    uint32_t pv_len;
    int32_t  pv_x[16];
    int32_t  pv_y[16];
} GomokuBuiltinResult;

/// Allocate a new vision context (`stability_frames` default 2, `min_confidence` default 0.40).
GomokuVisionCtx *gomoku_vision_new(int32_t stability_frames, float min_confidence);

/// Reset locked board geometry and stabilized board history (forces fresh board lock).
void gomoku_vision_reset(GomokuVisionCtx *ctx);

/// Free a vision context created by `gomoku_vision_new`.
void gomoku_vision_free(GomokuVisionCtx *ctx);

/// Process a raw BGRA8 frame directly from iOS CVPixelBuffer (`kCVPixelFormatType_32BGRA`).
/// `bytes_per_row` handles Apple IOSurface row stride padding natively with zero copies.
/// `rule_id`: 0=Freestyle, 1=Standard, 4=Renju.
int32_t gomoku_vision_process_bgra(GomokuVisionCtx         *ctx,
                                   const uint8_t           *bgra_ptr,
                                   uint32_t                 width,
                                   uint32_t                 height,
                                   uint32_t                 bytes_per_row,
                                   int32_t                  rule_id,
                                   GomokuVisionFrameResult *out_result);

/// Run the built-in pure-Rust VCF+PVS fallback engine on `cells[225]`.
int32_t gomoku_builtin_search(const uint8_t       *cells_225,
                              int32_t              side,
                              int32_t              rule_id,
                              int32_t              time_limit_ms,
                              GomokuBuiltinResult *out_result);

#ifdef __cplusplus
}
#endif
