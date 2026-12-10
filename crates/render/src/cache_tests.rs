//! Decoded-media cache: hits need the same allocation, and the byte budget bounds what is kept.

use std::sync::Arc;

use wordcraft_doc::Document;
use wordcraft_doc::props::Rgb;
use wordcraft_layout::display::{Draw, Stroke};

use super::{CACHE_BYTES, MediaCache, RenderOptions, render_items, wave_path};

#[test]
fn media_cache_only_hits_the_same_allocation() {
    let mut c: MediaCache<u32> = MediaCache::default();
    let a = Arc::new(vec![1u8, 2, 3]);
    let b = Arc::new(vec![1u8, 2, 3]);
    c.insert("pic", &a, 7, 3);
    assert_eq!(c.get("pic", &a), Some(7));
    assert_eq!(c.get("pic", &b), None, "equal bytes in another allocation are another picture");
    drop(a);
    assert_eq!(c.get("pic", &Arc::new(vec![1u8, 2, 3])), None, "a freed source's address isn't reused");
}

#[test]
fn media_cache_is_bounded_by_bytes_and_evicts_lru() {
    let mut c: MediaCache<u32> = MediaCache::default();
    let src = Arc::new(vec![0u8]);
    let third = CACHE_BYTES / 3;
    c.insert("a", &src, 1, third);
    c.insert("b", &src, 2, third);
    // Touch "a" so "b" becomes the least recently used entry.
    assert_eq!(c.get("a", &src), Some(1));
    c.insert("c", &src, 3, CACHE_BYTES / 2);
    assert_eq!(c.get("a", &src), Some(1), "recently used entry stays cached");
    assert_eq!(c.get("b", &src), None, "least recently used entry is evicted to make room");
    assert_eq!(c.get("c", &src), Some(3));
    assert!(c.bytes <= CACHE_BYTES);
    c.insert("huge", &src, 4, CACHE_BYTES + 1);
    assert_eq!(c.get("huge", &src), None, "a value over the whole budget is not kept");
}

#[test]
fn media_cache_prunes_dropped_sources_and_lets_sources_go() {
    let mut c: MediaCache<Option<u32>> = MediaCache::default();
    let src = Arc::new(vec![0u8; 1000]);
    c.insert("broken", &src, None, 0);
    c.insert("pic", &src, Some(1), 24);
    assert_eq!(c.bytes, 24, "an entry counts what it decoded to");
    assert_eq!(Arc::strong_count(&src), 1, "and doesn't keep its source alive");
    // A source over the whole budget is cached by what it decoded to (calloc'd, so cheap), so a
    // broken one isn't decoded again on every render either.
    let huge = Arc::new(vec![0u8; CACHE_BYTES + 1]);
    c.insert("huge", &huge, None, 0);
    assert_eq!(c.get("huge", &huge), Some(None));
    assert_eq!(CACHE_BYTES * 2, 256 * 1024 * 1024, "the image and vector caches share about 256 MB");

    let live = Arc::new(vec![1u8]);
    let dead = Arc::new(vec![2u8]);
    let half = CACHE_BYTES / 2 + 1;
    c.insert("live", &live, Some(2), half);
    c.insert("dead", &dead, Some(3), half / 2);
    drop(dead);
    // Inserting another half-budget entry prunes the dropped source without evicting "live".
    c.insert("live2", &live, Some(4), half / 2);
    assert_eq!(c.get("live", &live), Some(Some(2)), "live entry kept when dropped source is reclaimed");
    assert_eq!(c.get("live2", &live), Some(Some(4)));
}

/// A wave stroke starting around 1e20 never advanced (`x + step == x`), pushing curves until memory ran out.
#[test]
fn wave_stroke_at_a_huge_coordinate_ends() {
    assert!(wave_path(1e20, 0.0, 2e20, 0.0, 1.0).elements().len() < 3);
    assert!(wave_path(0.0, 0.0, 1e20, 0.0, 1.0).elements().len() < 20_100);
    assert!(wave_path(0.0, 0.0, 100.0, 0.0, 1.0).elements().len() > 10);
    assert!(wave_path(0.0, 0.0, 0.0, 100.0, 1.0).elements().len() > 10, "vertical wave strokes produce elements");
}

/// A freeform's joined subpaths (one DrawingML `a:path`) are filled even-odd: an outline inside
/// another is a hole even when both run the same way, as a letter's counter in a vector logo.
#[test]
fn even_odd_paths_leave_inner_outlines_empty() {
    use wordcraft_doc::graphic::PathSeg;
    let square = |a: f32, b: f32| vec![PathSeg::Move(a, a), PathSeg::Line(b, a), PathSeg::Line(b, b), PathSeg::Line(a, b), PathSeg::Close];
    let segs: Vec<PathSeg> = square(0.0, 40.0).into_iter().chain(square(10.0, 30.0)).collect();
    let alpha_at = |even_odd: bool, x: usize, y: usize| {
        let p = Draw::Path {
            segs: segs.clone(),
            fill: Some(wordcraft_layout::display::Paint::solid(Rgb(0x20, 0x2E, 0x55))),
            stroke: None,
            stroke_width: 0.0,
            dash: Vec::new(),
            cap: Default::default(),
            even_odd,
        };
        let r = render_items(&Document::new(), &[p], wordcraft_geom::Rect::new(0.0, 0.0, 40.0, 40.0), 1.0, &RenderOptions::default());
        r.pixels.get((y * r.width as usize + x) * 4 + 3).copied()
    };
    assert_eq!(alpha_at(true, 20, 20), Some(0), "the inner square is a hole");
    assert_eq!(alpha_at(true, 5, 20), Some(255), "the ring between them is filled");
    assert_eq!(alpha_at(false, 20, 20), Some(255), "non-zero fills the inner square");
}

/// A faded shape (in a dimmed header) is one layer: its outline over its fill doesn't add up.
#[test]
fn a_faded_shape_is_drawn_as_one_layer() {
    let shape = Draw::Shape {
        rect: wordcraft_geom::Rect::new(0.0, 0.0, 20.0, 20.0),
        kind: wordcraft_doc::para::ShapeKind::Rectangle,
        fill: Some(wordcraft_layout::display::Paint::solid(Rgb::BLACK)),
        stroke: Some(Rgb::BLACK),
        stroke_width: 4.0,
        dash: Vec::new(),
        cap: Default::default(),
        effects: Default::default(),
        corner: None,
    };
    let faded = Draw::Faded { alpha: 0.573, items: vec![shape] };
    let r = render_items(&Document::new(), &[faded], wordcraft_geom::Rect::new(0.0, 0.0, 20.0, 20.0), 1.0, &RenderOptions::default());
    let at = |x: usize, y: usize| r.pixels.get((y * r.width as usize + x) * 4 + 3).copied().unwrap_or(0) as i32;
    assert!((at(10, 10) - 146).abs() <= 1, "{}", at(10, 10));
    assert_eq!(at(1, 10), at(10, 10), "the outline over the fill is as faded as the fill");
}

/// #1740: a triple stroke is three lines across its direction, horizontal or vertical.
#[test]
fn triple_strokes_draw_three_lines() {
    let line = |x0: f32, y0: f32, x1: f32, y1: f32, stroke: Stroke| Draw::Line {
        x0,
        y0,
        x1,
        y1,
        width: 1.0,
        color: Rgb::BLACK,
        stroke,
        alpha: 1.0,
        text_bg: None,
    };
    // Dark runs met walking across the line at its middle.
    let runs = |it: Draw, vertical: bool| {
        let r = render_items(&Document::new(), &[it], wordcraft_geom::Rect::new(0.0, 0.0, 20.0, 20.0), 8.0, &RenderOptions::default());
        let mut n = 0;
        let mut inside = false;
        for i in 0..r.width.min(r.height) {
            let px = if vertical { r.pixel(i, 80) } else { r.pixel(80, i) };
            let dark = px[3] > 128;
            n += usize::from(dark && !inside);
            inside = dark;
        }
        n
    };
    assert_eq!(runs(line(2.0, 10.0, 18.0, 10.0, Stroke::Triple), false), 3, "horizontal triple");
    assert_eq!(runs(line(10.0, 2.0, 10.0, 18.0, Stroke::Triple), true), 3, "vertical triple");
    assert_eq!(runs(line(2.0, 10.0, 18.0, 10.0, Stroke::Double), false), 2, "horizontal double");
}
