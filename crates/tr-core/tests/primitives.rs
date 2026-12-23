use tr_core::{Color, IVec2, Rect, Vec2};

#[test]
fn vector_arithmetic_and_dot_product() {
    let v = Vec2::new(-3.0, 4.0);
    let w = Vec2::new(4.0, 3.0);
    assert_eq!(v + w, Vec2::new(1.0, 7.0));
    assert_eq!(v - w, Vec2::new(-7.0, 1.0));
    assert_eq!(v * -2.0, Vec2::new(6.0, -8.0));
    assert_eq!(v.dot(w), 0.0);
    assert_eq!(v.length_squared(), 25.0);
    assert_eq!(v + Vec2::ZERO, v);
}

#[test]
fn grid_points_on_right_and_bottom_belong_to_the_next_rectangle() {
    let rect = Rect::new(-2, -1, 4, 3);
    assert!(rect.contains(IVec2::new(-2, -1)));
    assert!(rect.contains(IVec2::new(1, 1)));
    for (x, y) in [(-3, 0), (0, -2), (2, 0), (0, 2)] {
        assert!(!rect.contains(IVec2::new(x, y)));
    }
}

#[test]
fn intersection_is_symmetric_and_excludes_touching_edges() {
    let rect = Rect::new(-2, -3, 6, 8);
    let overlap = Rect::new(1, -4, 8, 6);
    assert_eq!(rect.intersection(overlap), Some(Rect::new(1, -3, 3, 5)));
    assert_eq!(rect.intersection(overlap), overlap.intersection(rect));
    assert!(rect.intersects(overlap));
    assert_eq!(rect.intersection(rect), Some(rect));
    for other in [
        Rect::new(4, 1, 2, 2),
        Rect::new(1, 5, 2, 2),
        Rect::new(-9, -9, 2, 2),
    ] {
        assert_eq!(rect.intersection(other), None);
        assert!(!other.intersects(rect));
    }
}

#[test]
fn empty_rectangles_inside_a_larger_one_have_no_overlap() {
    let outer = Rect::new(-1, -1, 10, 10);
    for empty in [
        Rect::new(0, 0, 0, 4),
        Rect::new(0, 0, 4, 0),
        Rect::default(),
    ] {
        assert!(empty.is_empty());
        assert!(!empty.contains(IVec2::new(0, 0)));
        assert!(!outer.intersects(empty));
        assert!(!empty.intersects(outer));
    }
}

#[test]
fn widened_edges_handle_extreme_coordinates_without_wrapping() {
    let low = Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
    let high = Rect::new(i32::MAX, i32::MAX, u32::MAX, u32::MAX);
    assert_eq!(low.right(), i64::from(i32::MAX));
    assert_eq!(high.bottom(), i64::from(i32::MAX) + i64::from(u32::MAX));
    assert!(high.contains(IVec2::new(i32::MAX, i32::MAX)));
    assert!(!low.intersects(high));
    assert_eq!(high.intersection(high), Some(high));
    let corner = Rect::new(i32::MAX - 1, i32::MAX - 1, 2, 2);
    assert_eq!(
        corner.intersection(high),
        Some(Rect::new(i32::MAX, i32::MAX, 1, 1))
    );
}

#[test]
fn rgba_round_trip_preserves_transparent_color_channels() {
    let bytes = [91, 37, 255, 0];
    assert_eq!(Color::from(bytes), Color::rgba(91, 37, 255, 0));
    assert_eq!(<[u8; 4]>::from(Color::from(bytes)), bytes);
    assert_eq!(Color::rgb(1, 2, 3).to_rgba8(), [1, 2, 3, 255]);
    assert_eq!(Color::TRANSPARENT.to_rgba8(), [0; 4]);
    assert_eq!(Color::BLACK.to_rgba8(), [0, 0, 0, 255]);
    assert_eq!(Color::WHITE.to_rgba8(), [255; 4]);
}
