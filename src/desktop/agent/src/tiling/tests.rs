//! The tiling model's own checks: the arrangement's numbers, not its pixels.

use super::*;

fn panes(names: &[&str]) -> Vec<Pane> {
    names.iter().map(|name| name.to_string()).collect()
}

fn area() -> Rect {
    // What a 1440 × 900 window leaves under the titlebar.
    Rect::new(0., 0., 1440., 856.)
}

fn small() -> Rect {
    // A 1280 × 800 window's content: three rows no longer fit.
    Rect::new(0., 0., 1280., 756.)
}

/// Every pane keeps the minimum, sits inside the area, and shares no point
/// with another pane: what a still would show.
fn assert_sane(fitted: &Fitted, area: Rect) {
    for (pane, rect) in &fitted.panes {
        assert!(rect.usable(), "{pane} {rect:?} is under the minimum");
        assert!(
            rect.x >= area.x - 0.01
                && rect.y >= area.y - 0.01
                && rect.right() <= area.right() + 0.01
                && rect.bottom() <= area.bottom() + 0.01,
            "{pane} {rect:?} leaves {area:?}"
        );
    }
    for (index, (a, one)) in fitted.panes.iter().enumerate() {
        for (b, other) in fitted.panes.iter().skip(index + 1) {
            let overlap_w = (one.right().min(other.right()) - one.x.max(other.x)).max(0.);
            let overlap_h = (one.bottom().min(other.bottom()) - one.y.max(other.y)).max(0.);
            assert!(
                overlap_w * overlap_h <= 0.01,
                "{a} {one:?} overlaps {b} {other:?}"
            );
        }
    }
    for divider in &fitted.dividers {
        assert!(
            divider.rect.x >= area.x - 0.01
                && divider.rect.right() <= area.right() + 0.01
                && divider.rect.y >= area.y - 0.01
                && divider.rect.bottom() <= area.bottom() + 0.01,
            "divider {} leaves the area",
            divider.key()
        );
    }
}

#[test]
fn an_untouched_run_lies_out_in_the_grid_the_area_asks_for() {
    // 2×2 for 4, three columns for 6, 3×3 for 9, and a short last row for the
    // counts in between.
    for (count, cols) in [(1, 1), (2, 2), (3, 2), (4, 2), (5, 3), (6, 3), (9, 3)] {
        let names: Vec<String> = (0..count).map(|at| format!("pane-{at}")).collect();
        let layout = Layout::auto(&names, area());
        let fitted = layout.fit(area());
        assert_eq!(
            fitted.panes.len(),
            count,
            "{count} panes at {} × {} fit",
            area().w,
            area().h
        );
        assert_sane(&fitted, area());
        assert_eq!(
            layout.panes(),
            names,
            "{count} panes keep their reading order"
        );
        // A row of the grid holds at most `cols` panes: the count of panes
        // sharing the top edge.
        let top = fitted.panes[0].1.y;
        let in_first_row = fitted
            .panes
            .iter()
            .filter(|(_, rect)| (rect.y - top).abs() < 0.01)
            .count();
        assert_eq!(
            in_first_row,
            cols.min(count),
            "{count} panes: {cols} columns"
        );
    }
}

#[test]
fn a_full_grid_divides_the_area_evenly_and_leaves_no_overlap() {
    let layout = Layout::auto(&panes(&["a", "b", "c", "d"]), area());
    let fitted = layout.fit(area());
    assert_eq!(fitted.panes.len(), 4);
    assert_sane(&fitted, area());
    let (a, b, c, d) = (
        fitted.rect_of("a").unwrap(),
        fitted.rect_of("b").unwrap(),
        fitted.rect_of("c").unwrap(),
        fitted.rect_of("d").unwrap(),
    );
    // Two columns of the same width, two rows of the same height.
    assert!((a.w - b.w).abs() < 0.01 && (a.w - area().w / 2.).abs() < GAP);
    assert!((a.h - c.h).abs() < 0.01 && (a.h - area().h / 2.).abs() < GAP);
    // Reading order: a left of b, above c.
    assert!(a.x < b.x && a.y < c.y);
    // The whole area is used: the far pane reaches the far edge.
    assert!((d.right() - area().right()).abs() < 0.01);
    assert!((d.bottom() - area().bottom()).abs() < 0.01);
    // One divider per split: three for four panes.
    assert_eq!(fitted.dividers.len(), 3);
}

#[test]
fn a_narrower_window_parks_panes_in_the_strip_and_widening_brings_them_back() {
    let names: Vec<Pane> = (0..9).map(|at| format!("pane-{at}")).collect();
    let mut layout = Layout::auto(&names, area());
    let wide = layout.fit(area());
    assert_eq!(wide.panes.len(), 9, "nine panes fit at 1440 × 900");
    assert_sane(&wide, area());
    assert_eq!(wide.parked, 0);

    let narrow = layout.fit(small());
    assert!(
        narrow.panes.len() < 9,
        "nine panes do not all fit at 1280 × 800"
    );
    assert_sane(&narrow, small());
    assert_eq!(narrow.panes.len() + narrow.overflow.len(), 9);
    assert_eq!(narrow.parked, 0, "the area parked them, not the person");

    // The arrangement was read, not edited: the same area fits the same
    // panes in the same places again.
    let again = layout.fit(area());
    assert_eq!(again, wide);
    assert_eq!(layout.panes(), names, "every pane is still placed");

    // A person's parked panes stay parked at any size.
    layout.close("pane-4");
    let wider = layout.fit(area());
    assert_eq!(wider.panes.len(), 8);
    assert_eq!(wider.parked, 1);
    assert!(wider.overflow.contains(&"pane-4".to_string()));
}

#[test]
fn the_last_pane_stays_even_in_an_area_too_small_for_it() {
    let layout = Layout::auto(&panes(&["a", "b"]), area());
    let tiny = Rect::new(0., 0., 200., 120.);
    let fitted = layout.fit(tiny);
    assert_eq!(fitted.panes.len(), 1, "one pane stays rather than none");
    assert_eq!(fitted.overflow, vec!["b".to_string()]);
}

#[test]
fn closing_a_pane_parks_it_in_the_strip_and_showing_it_puts_it_back() {
    let mut layout = Layout::auto(&panes(&["a", "b", "c", "d"]), area());
    assert!(layout.close("b"));
    assert!(!layout.close("b"), "already parked");
    let fitted = layout.fit(area());
    assert_eq!(fitted.panes.len(), 3);
    assert_eq!(fitted.overflow, vec!["b".to_string()]);
    assert_eq!(fitted.parked, 1);
    assert_sane(&fitted, area());
    // The panes that stayed took the room: three panes fill the area.
    assert_eq!(fitted.panes.iter().filter(|(_, r)| r.usable()).count(), 3);

    assert!(layout.show("b", Some("a"), DropZone::Right, area()));
    let back = layout.fit(area());
    assert_eq!(back.panes.len(), 4);
    assert!(back.overflow.is_empty());
    let a = back.rect_of("a").unwrap();
    let b = back.rect_of("b").unwrap();
    assert!(b.x > a.x, "b sits to the right of a: {a:?} {b:?}");
    assert!((b.y - a.y).abs() < 0.01, "and on the same row");
    assert_sane(&back, area());
}

#[test]
fn a_pane_dropped_on_a_side_lands_on_that_side() {
    // Above or below needs the height for two panes in the target's cell, so
    // those two are checked in a window tall enough to keep both usable.
    let tall = Rect::new(0., 0., 1440., 1200.);
    for (zone, side, space) in [
        (DropZone::Left, "left", area()),
        (DropZone::Right, "right", area()),
        (DropZone::Top, "top", tall),
        (DropZone::Bottom, "bottom", tall),
    ] {
        let mut layout = Layout::auto(&panes(&["a", "b", "c", "d"]), space);
        assert!(layout.drag("d", Some("a"), zone), "{side}");
        let after = layout.fit(space);
        assert_eq!(after.panes.len(), 4, "{side}");
        assert_sane(&after, space);
        let a = after.rect_of("a").unwrap();
        let d = after.rect_of("d").unwrap();
        assert!(
            (a.w - d.w).abs() < 0.01 || (a.h - d.h).abs() < 0.01,
            "{side}: the two share the target's cell, {a:?} {d:?}"
        );
        match zone {
            DropZone::Left => {
                assert!(d.right() <= a.x + 0.01, "d {d:?} a {a:?}");
                assert!((d.y - a.y).abs() < 0.01);
            }
            DropZone::Right => {
                assert!(d.x >= a.right() - 0.01, "d {d:?} a {a:?}");
                assert!((d.y - a.y).abs() < 0.01);
            }
            DropZone::Top => {
                assert!(d.bottom() <= a.y + 0.01, "d {d:?} a {a:?}");
                assert!((d.x - a.x).abs() < 0.01);
            }
            _ => {
                assert!(d.y >= a.bottom() - 0.01, "d {d:?} a {a:?}");
                assert!((d.x - a.x).abs() < 0.01);
            }
        }
    }
}

#[test]
fn a_drop_that_would_squeeze_a_pane_leaves_it_in_the_strip_instead() {
    // 1440 × 856 holds two rows of panes: one cut in half vertically would be
    // 208 points tall, under the minimum, so a pane waits in the strip.
    let mut layout = Layout::auto(&panes(&["a", "b", "c", "d"]), area());
    assert!(layout.drag("d", Some("a"), DropZone::Top));
    let after = layout.fit(area());
    assert_eq!(after.panes.len(), 3);
    assert_eq!(after.overflow.len(), 1);
    assert_sane(&after, area());
}

#[test]
fn trading_places_leaves_every_split_where_it_was() {
    let mut layout = Layout::auto(&panes(&["a", "b", "c", "d"]), area());
    let before = layout.fit(area());
    assert!(layout.drag("a", Some("d"), DropZone::Center));
    let after = layout.fit(area());
    assert_eq!(after.rect_of("a"), before.rect_of("d"));
    assert_eq!(after.rect_of("d"), before.rect_of("a"));
    assert_eq!(after.dividers.len(), before.dividers.len());
    assert_sane(&after, area());
    // Dropping a pane on itself changes nothing.
    assert!(!layout.drag("a", Some("a"), DropZone::Left));
}

#[test]
fn expanding_a_pane_gives_it_the_whole_area_and_restoring_gives_the_split_back() {
    let mut layout = Layout::auto(&panes(&["a", "b", "c", "d"]), area());
    let before = layout.fit(area());
    assert!(layout.expand("c"));
    let full = layout.fit(area());
    assert_eq!(full.panes, vec![("c".to_string(), area())]);
    assert!(full.dividers.is_empty());
    assert_eq!(full.overflow.len(), before.overflow.len());
    assert!(layout.restore());
    assert!(!layout.restore(), "nothing left to restore");
    assert_eq!(layout.fit(area()), before, "the split came back exactly");
    // A pane that is not in the run cannot be expanded.
    assert!(!layout.expand("nowhere"));
}

#[test]
fn a_dragged_divider_moves_its_cut_and_stops_at_the_minimum() {
    let mut layout = Layout::auto(&panes(&["a", "b"]), area());
    // The divider is named by the panes either side of it.
    let divider = layout.fit(area()).dividers[0].clone();
    assert_eq!(
        (divider.before.as_str(), divider.after.as_str()),
        ("a", "b")
    );
    assert!(layout.set_ratio_between(&divider.before, &divider.after, 1. / 3., area()));
    let fitted = layout.fit(area());
    let a = fitted.rect_of("a").unwrap();
    assert!((a.w - (area().w - GAP) / 3.).abs() < 0.01, "{a:?}");
    assert_sane(&fitted, area());
    // Dragging past the minimum stops where both panes stay usable.
    assert!(layout.set_ratio_between("a", "b", 0.99, area()));
    let fitted = layout.fit(area());
    let a = fitted.rect_of("a").unwrap();
    let b = fitted.rect_of("b").unwrap();
    assert!(a.usable() && b.usable(), "{a:?} {b:?}");
    assert!((b.w + a.w + GAP - area().w).abs() < 0.01);
    assert!(matches!(layout.ratio_between("a", "b"), Some(ratio) if ratio < 0.8));
    // The divider's own rect follows the cut.
    let divider = &layout.fit(area()).dividers[0];
    assert!((divider.rect.x - a.right()).abs() < 0.01);
    // A pair of panes with no cut between them has no divider to drag.
    assert!(!layout.set_ratio_between("a", "c", 0.5, area()));
    assert_eq!(layout.ratio_between("a", "c"), None);
}

#[test]
fn a_split_needs_room_for_the_panes_under_it() {
    // A row of two inside a stack of two: the row's divider cannot starve
    // either pane, however far it is dragged.
    let mut layout = Layout::auto(&panes(&["a", "b", "c"]), area());
    let divider = layout
        .fit(area())
        .dividers
        .into_iter()
        .find(|divider| divider.dir == Dir::Row)
        .expect("three panes in a 2 × 2 grid have a row split");
    for ratio in [0.00001, 0.9999] {
        assert!(layout.set_ratio_between(&divider.before, &divider.after, ratio, area()));
        let fitted = layout.fit(area());
        assert_sane(&fitted, area());
        assert!(fitted.panes.iter().all(|(_, rect)| rect.usable()));
    }
}

#[test]
fn a_divider_is_still_draggable_while_panes_wait_in_the_strip() {
    let names: Vec<Pane> = (0..9).map(|at| format!("pane-{at}")).collect();
    let mut layout = Layout::auto(&names, area());
    let small = small();
    let dividers = layout.fit(small).dividers;
    assert!(
        !dividers.is_empty(),
        "the fitted arrangement still has cuts"
    );
    let divider = &dividers[0];
    assert!(layout.set_ratio_between(&divider.before, &divider.after, 0.6, small));
    let fitted = layout.fit(small);
    assert_sane(&fitted, small);
}

#[test]
fn a_drop_zone_is_the_nearest_side_and_the_middle_when_none_is_near() {
    let rect = Rect::new(100., 100., 400., 300.);
    assert_eq!(zone_at(rect, (110., 250.), 0.3), DropZone::Left);
    assert_eq!(zone_at(rect, (490., 250.), 0.3), DropZone::Right);
    assert_eq!(zone_at(rect, (300., 110.), 0.3), DropZone::Top);
    assert_eq!(zone_at(rect, (300., 390.), 0.3), DropZone::Bottom);
    assert_eq!(zone_at(rect, (300., 250.), 0.3), DropZone::Center);
    // A point outside still resolves, to the side it is nearest.
    assert_eq!(zone_at(rect, (-20., 250.), 0.3), DropZone::Left);
}

#[test]
fn the_pane_under_a_point_is_the_one_drawn_there() {
    let layout = Layout::auto(&panes(&["a", "b", "c", "d"]), area());
    let fitted = layout.fit(area());
    for (pane, rect) in &fitted.panes {
        assert_eq!(
            fitted.pane_at((rect.x + rect.w / 2., rect.y + rect.h / 2.)),
            Some(pane)
        );
        assert_eq!(fitted.rect_of(pane), Some(*rect));
    }
    // Outside the area no pane is under the pointer.
    assert_eq!(fitted.pane_at((-10., -10.)), None);
}

#[test]
fn a_layout_survives_being_written_down_and_read_back() {
    let mut layout = Layout::auto(&panes(&["a", "b", "c", "d", "e"]), area());
    layout.close("c");
    layout.drag("e", Some("a"), DropZone::Top);
    layout.expand("a");
    let json = layout.to_json();
    let read = Layout::from_json(&json).expect("a written layout reads back");
    assert_eq!(read, layout);
    assert_eq!(read.fit(area()), layout.fit(area()));
    // An empty layout writes down as nothing, and reads back.
    let empty = Layout::default();
    assert_eq!(Layout::from_json(&empty.to_json()), Some(empty));
    assert!(Layout::from_json(&json!({})).is_some());
    assert!(Layout::from_json(&json!({ "tree": { "pane": 3 } })).is_none());
}

#[test]
fn a_run_rearranged_goes_back_to_the_grid_the_area_asks_for() {
    let mut layout = Layout::auto(&panes(&["a", "b", "c", "d"]), area());
    layout.close("d");
    layout.drag("c", Some("a"), DropZone::Left);
    assert_eq!(layout.fit(area()).panes.len(), 3);
    layout.rearrange(area());
    let fitted = layout.fit(area());
    assert_eq!(fitted.panes.len(), 3, "the parked pane stays parked");
    let mut placed = layout.panes();
    placed.sort();
    assert_eq!(
        placed,
        vec!["a".to_string(), "b".to_string(), "c".to_string()]
    );
    assert_sane(&fitted, area());
    assert_eq!(fitted.overflow, vec!["d".to_string()]);
}

#[test]
fn a_zone_beside_a_pane_cuts_along_its_own_axis() {
    assert_eq!(Dir::of_zone(DropZone::Left), Dir::Row);
    assert_eq!(Dir::of_zone(DropZone::Right), Dir::Row);
    assert_eq!(Dir::of_zone(DropZone::Top), Dir::Col);
    assert_eq!(Dir::of_zone(DropZone::Bottom), Dir::Col);
    // A left drop wraps the target and the pane in a row whose first child is
    // the dropped one.
    let tree = insert(
        Node::leaf("target"),
        "target",
        "moved".to_string(),
        DropZone::Left,
    )
    .unwrap();
    assert_eq!(
        tree.panes(),
        vec!["moved".to_string(), "target".to_string()]
    );
    let Node::Split { dir, .. } = tree else {
        panic!("a drop beside a pane makes a split");
    };
    assert_eq!(dir, Dir::Row);
}

#[test]
fn two_panes_can_start_side_by_side_and_a_missing_pane_is_not_moved() {
    let mut layout = Layout::auto(&panes(&["left", "right"]), area());
    let fitted = layout.fit(area());
    assert_eq!(fitted.panes.len(), 2);
    assert_sane(&fitted, area());
    assert!(!layout.drag("left", Some("nowhere"), DropZone::Right));
    assert!(!layout.drag("nowhere", Some("left"), DropZone::Right));
    assert!(!layout.close("nowhere"));
    assert_eq!(layout.panes().len(), 2);
}

#[test]
fn panes_fill_a_tall_narrow_area_too() {
    // The window may be taller than it is wide: whatever grid it picks, the
    // panes it keeps are usable and inside it.
    let tall = Rect::new(0., 0., 900., 1200.);
    let names: Vec<Pane> = (0..5).map(|at| format!("pane-{at}")).collect();
    let layout = Layout::auto(&names, tall);
    let fitted = layout.fit(tall);
    assert!(!fitted.panes.is_empty());
    assert_sane(&fitted, tall);
    assert_eq!(fitted.panes.len() + fitted.overflow.len(), 5);
}
