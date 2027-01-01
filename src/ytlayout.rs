//! Pure layout math for the Windows YouTube view's bounded search-results field.
//!
//! The YouTube view keeps the same window height (822 logical px) and a constant card
//! height whether or not results are shown. Search results live inside a fixed-size,
//! clipped field holding at most [`YT_VISIBLE`] rows; any further rows are reached by
//! scrolling inside the field (mouse wheel or the scrollbar). Nothing in this module
//! touches the Win32 API, so the rules are unit-testable on any host.

/// Logical (96 DPI) window size — the main window height never changes between views.
pub const WINDOW_W: f32 = 480.0;
pub const WINDOW_H: f32 = 822.0;

/// YouTube view main card (logical px). Constant height: it does NOT grow when results appear.
pub const YT_CARD_LEFT: f32 = 16.0;
pub const YT_CARD_TOP: f32 = 88.0;
pub const YT_CARD_RIGHT: f32 = 464.0;
pub const YT_CARD_BOTTOM: f32 = 616.0;

/// Bounded results field inside the card (logical px).
pub const YT_FIELD_LEFT: f32 = 24.0;
pub const YT_FIELD_TOP: f32 = 360.0;
pub const YT_FIELD_RIGHT: f32 = 458.0;
pub const YT_FIELD_BOTTOM: f32 = 610.0;

/// Search-result rows inside the field (logical px).
pub const YT_ROW_LEFT: f32 = 28.0;
pub const YT_ROW_RIGHT: f32 = 452.0;
pub const YT_ROW_TOP: f32 = 368.0;
pub const YT_ROW_H: f32 = 44.0;
pub const YT_ROW_PITCH: f32 = 48.0;
pub const YT_VISIBLE: usize = 5;

/// Slim scrollbar drawn inside the right edge of the field.
pub const YT_SCROLLBAR_X0: f32 = 453.0;
pub const YT_SCROLLBAR_X1: f32 = 457.0;
/// Generous hit area around the scrollbar for dragging it with the mouse (starts right at
/// the row edge so it never competes with clicking a result row).
pub const YT_SCROLLBAR_HIT_LEFT: f32 = 452.0;
pub const YT_SCROLLBAR_HIT_RIGHT: f32 = 463.0;
pub const YT_SCROLLBAR_HIT_TOP: f32 = 362.0;
pub const YT_SCROLLBAR_HIT_BOTTOM: f32 = 608.0;

/// Height of the rows area (the 5-row field content), logical px.
pub fn list_height() -> f32 {
    YT_VISIBLE as f32 * YT_ROW_PITCH - (YT_ROW_PITCH - YT_ROW_H)
}

/// Clamp a scroll offset (in rows) to the valid range for `total` results.
pub fn scroll_clamped(total: usize, scroll: usize) -> usize {
    scroll.min(total.saturating_sub(YT_VISIBLE))
}

/// How many rows are visible for `total` results at `scroll`.
pub fn visible_rows(total: usize, scroll: usize) -> usize {
    YT_VISIBLE.min(total.saturating_sub(scroll_clamped(total, scroll)))
}

/// Logical top of the `i`-th visible row (0-based inside the field).
pub fn row_top(i: usize) -> f32 {
    YT_ROW_TOP + i as f32 * YT_ROW_PITCH
}

/// Scroll offset after one mouse-wheel event. Negative `wheel_delta` scrolls down (Windows
/// sends -120 per notch).
pub fn scroll_after_wheel(total: usize, scroll: usize, wheel_delta: i32) -> usize {
    if wheel_delta == 0 {
        return scroll_clamped(total, scroll);
    }
    let max = total.saturating_sub(YT_VISIBLE) as i32;
    if max <= 0 {
        return 0;
    }
    let step = if wheel_delta < 0 { 1 } else { -1 } * (wheel_delta.abs() / 120).max(1);
    (scroll_clamped(total, scroll) as i32 + step).clamp(0, max) as usize
}

/// Scrollbar thumb geometry in logical px: `(track_top, track_bottom, thumb_top, thumb_bottom)`.
/// `None` when every result already fits in the field.
pub fn scrollbar_thumb(total: usize, scroll: usize) -> Option<(f32, f32, f32, f32)> {
    if total <= YT_VISIBLE {
        return None;
    }
    let track_top = YT_ROW_TOP;
    let track_bottom = YT_ROW_TOP + list_height();
    let track_h = track_bottom - track_top;
    let thumb_h = (track_h * YT_VISIBLE as f32 / total as f32)
        .max(24.0)
        .min(track_h);
    let max_scroll = (total - YT_VISIBLE) as f32;
    let frac = (scroll_clamped(total, scroll) as f32 / max_scroll.max(1.0)).clamp(0.0, 1.0);
    let thumb_top = track_top + (track_h - thumb_h) * frac;
    Some((track_top, track_bottom, thumb_top, thumb_top + thumb_h))
}

/// New scroll offset when the scrollbar thumb is dragged so its grab point sits at
/// `logical_y`. `grab` is the logical offset (px) from the thumb's top edge to the grab point.
pub fn scroll_from_thumb(total: usize, logical_y: f32, grab: f32) -> usize {
    let max_scroll = total.saturating_sub(YT_VISIBLE);
    if max_scroll == 0 {
        return 0;
    }
    let list_h = list_height();
    let thumb_h = (list_h * YT_VISIBLE as f32 / total as f32)
        .max(24.0)
        .min(list_h);
    let travel = (list_h - thumb_h).max(0.001);
    let frac = ((logical_y - YT_ROW_TOP - grab) / travel).clamp(0.0, 1.0);
    (frac * max_scroll as f32).round() as usize
}

/// Whether the field's constant geometry stays inside the card and the fixed window.
#[cfg(test)]
pub fn layout_is_bounded() -> bool {
    YT_FIELD_TOP >= 0.0
        && YT_FIELD_BOTTOM <= YT_CARD_BOTTOM
        && YT_ROW_TOP >= YT_FIELD_TOP
        && YT_ROW_TOP + list_height() <= YT_FIELD_BOTTOM
        && YT_ROW_LEFT >= YT_FIELD_LEFT
        && YT_ROW_RIGHT <= YT_SCROLLBAR_HIT_LEFT
        && YT_SCROLLBAR_X0 >= YT_ROW_RIGHT
        && YT_SCROLLBAR_X1 <= YT_FIELD_RIGHT
        && YT_CARD_BOTTOM <= WINDOW_H
        && YT_CARD_RIGHT <= WINDOW_W
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_and_rows_stay_inside_card_and_window() {
        assert!(layout_is_bounded());
        assert_eq!(list_height(), 236.0);
        assert_eq!(row_top(0), 368.0);
        assert_eq!(row_top(YT_VISIBLE - 1) + YT_ROW_H, 604.0);
    }

    #[test]
    fn scroll_is_clamped_to_result_count() {
        assert_eq!(scroll_clamped(0, 5), 0);
        assert_eq!(scroll_clamped(3, 2), 0); // 3 results fit in the 5-row field
        assert_eq!(scroll_clamped(11, 4), 4);
        assert_eq!(scroll_clamped(11, 99), 6); // last page starts at 6 of 11
        assert_eq!(scroll_clamped(40, 999), 35);
        assert_eq!(scroll_clamped(50, 7), 7);
    }

    #[test]
    fn visible_rows_never_exceed_the_field() {
        assert_eq!(visible_rows(50, 0), 5);
        assert_eq!(visible_rows(50, 47), 5); // clamped to the last page (45..50)
        assert_eq!(visible_rows(50, 45), 5);
        assert_eq!(visible_rows(11, 6), 5);
        assert_eq!(visible_rows(11, 100), 5);
        assert_eq!(visible_rows(2, 0), 2);
        assert_eq!(visible_rows(0, 0), 0);
    }

    #[test]
    fn wheel_scrolls_one_row_per_notch_both_ways() {
        assert_eq!(scroll_after_wheel(50, 0, -120), 1);
        assert_eq!(scroll_after_wheel(50, 1, 120), 0);
        assert_eq!(scroll_after_wheel(50, 0, 120), 0);
        assert_eq!(scroll_after_wheel(50, 45, -120), 45);
        assert_eq!(scroll_after_wheel(50, 44, -360), 45);
        assert_eq!(scroll_after_wheel(3, 0, -120), 0);
        assert_eq!(scroll_after_wheel(0, 0, -120), 0);
    }

    #[test]
    fn scrollbar_appears_only_when_results_overflow() {
        assert!(scrollbar_thumb(5, 0).is_none());
        let (tt, tb, top, bottom) = scrollbar_thumb(11, 0).unwrap();
        assert_eq!((tt, tb), (368.0, 604.0));
        assert!(top >= tt && bottom <= tb);
        // At the bottom of the list the thumb reaches the bottom of the track.
        let (_, _, top_end, bottom_end) = scrollbar_thumb(11, 6).unwrap();
        assert!((bottom_end - tb).abs() < 0.001);
        assert!(top_end >= top);
        // The thumb never gets shorter than 24 logical px.
        let (_, _, top_big, bottom_big) = scrollbar_thumb(500, 0).unwrap();
        assert!(bottom_big - top_big >= 24.0 - 0.001);
    }

    #[test]
    fn dragging_thumb_maps_to_scroll_offset() {
        // Grab the top of the thumb at its top position: scroll stays at 0.
        assert_eq!(scroll_from_thumb(50, YT_ROW_TOP, 0.0), 0);
        // Dragging the thumb to the bottom of the track reaches the last page.
        let (_, _, _, _) = scrollbar_thumb(50, 0).unwrap();
        let list_h = list_height();
        let thumb_h = (list_h * YT_VISIBLE as f32 / 50.0).max(24.0).min(list_h);
        let last_y = YT_ROW_TOP + (list_h - thumb_h) + thumb_h;
        assert_eq!(scroll_from_thumb(50, last_y, thumb_h), 45);
        // Midway through the travel gives a middle page.
        let mid_y = YT_ROW_TOP + (list_h - thumb_h) * 0.5;
        let s = scroll_from_thumb(50, mid_y, 0.0);
        assert!(s > 0 && s < 45);
        // No scrollbar → no movement.
        assert_eq!(scroll_from_thumb(3, 500.0, 0.0), 0);
    }

    #[test]
    fn field_is_drawn_inside_the_bounded_card() {
        // Rows end above the field's bottom border, the scrollbar sits between the row's
        // right edge and the field's right border, and the card ends inside the window.
        let last_row_bottom = row_top(YT_VISIBLE - 1) + YT_ROW_H;
        assert!(last_row_bottom <= YT_FIELD_BOTTOM);
        assert!(YT_ROW_RIGHT <= YT_SCROLLBAR_X0);
        assert!(YT_SCROLLBAR_X1 <= YT_FIELD_RIGHT);
        assert!(YT_CARD_BOTTOM <= WINDOW_H);
    }
}
