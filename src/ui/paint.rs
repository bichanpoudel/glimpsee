use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, TextureId, Vec2, epaint::Vertex, pos2};

/// Draws a texture turned clockwise by `turns` quarter turns to fill `rect`.
pub fn texture(painter: &Painter, id: TextureId, rect: Rect, turns: u8) {
    let uv = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let mut mesh = Mesh::with_texture(id);
    for (i, pos) in corners.into_iter().enumerate() {
        mesh.vertices.push(Vertex {
            pos,
            uv: uv[(i + 4 - turns as usize % 4) % 4],
            color: Color32::WHITE,
        });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    painter.add(mesh);
}

pub fn turned(size: Vec2, turns: u8) -> Vec2 {
    if turns % 2 == 1 { size.yx() } else { size }
}

/// Maps a point in 0..1 page space to the same point after clockwise quarter turns.
pub fn turn_point(x: f32, y: f32, turns: u8) -> Pos2 {
    match turns % 4 {
        0 => pos2(x, y),
        1 => pos2(1.0 - y, x),
        2 => pos2(1.0 - x, 1.0 - y),
        _ => pos2(y, 1.0 - x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_moves_the_top_left_corner_clockwise() {
        assert_eq!(turn_point(0.0, 0.0, 1), pos2(1.0, 0.0));
        assert_eq!(turn_point(0.0, 0.0, 2), pos2(1.0, 1.0));
        assert_eq!(turn_point(0.0, 0.0, 3), pos2(0.0, 1.0));
    }
}
