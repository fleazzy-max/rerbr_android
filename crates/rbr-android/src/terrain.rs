//! The stage's surface under the car: a grid of the triangles' x/z footprints, queried for the height and the normal.
//!
//! The car has no physics world yet (`sim`), so nothing holds it up: without this it sits at the start's height while the
//! road rises and falls beneath it. The field is built once, off the render thread, and answers "what is the surface at
//! (x, z), nearest to y" in a handful of triangle tests.
//!
//! It is a surface, not a collider: a wall is a vertical triangle with no x/z footprint, so it is skipped, and the car
//! still drives through it. Stage collision arrives with the game's own physics.

use crate::stage::Drawable;

/// The most cells a side is split into: the stage is kilometres long and a phone has a few hundred thousand triangles,
/// so a cell holds a handful of them and a query stays a handful of tests.
const MOST_CELLS: usize = 512;
/// The smallest cell, in metres. Below this the grid is more cells than the stage has triangles per metre.
const LEAST_CELL: f32 = 2.0;

/// The stage's triangles, bucketed by where they lie in x/z.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    origin: [f32; 2],
    cell: f32,
    cols: usize,
    rows: usize,
    /// The triangle index of each triangle whose x/z footprint touches the cell, row-major.
    cells: Vec<Vec<u32>>,
    /// Every triangle, as its three corners, so a query does not go back to the positions and the indices.
    triangles: Vec<[[f32; 3]; 3]>,
}

impl Field {
    /// The field of a stage's triangles, or `None` when there are none with a finite x/z footprint.
    pub fn build(geometry: &Drawable) -> Option<Field> {
        let triangles = geometry
            .indices
            .chunks_exact(3)
            .filter_map(|corner| {
                let [a, b, c] = [corner[0], corner[1], corner[2]].map(|index| geometry.positions.get(index as usize));
                Some([*a?, *b?, *c?])
            })
            .filter(|corners| corners.iter().all(|corner| corner.iter().all(|value| value.is_finite())))
            .collect::<Vec<_>>();
        if triangles.is_empty() {
            return None;
        }
        let mut low = [f32::MAX; 2];
        let mut high = [f32::MIN; 2];
        for corner in triangles.iter().flatten() {
            for axis in 0..2 {
                let value = corner[axis * 2];
                low[axis] = low[axis].min(value);
                high[axis] = high[axis].max(value);
            }
        }
        let extent = (high[0] - low[0]).max(high[1] - low[1]).max(1.0);
        let cell = (extent / MOST_CELLS as f32).max(LEAST_CELL);
        let cols = (((high[0] - low[0]) / cell).ceil() as usize).clamp(1, MOST_CELLS);
        let rows = (((high[1] - low[1]) / cell).ceil() as usize).clamp(1, MOST_CELLS);
        let mut cells = vec![Vec::new(); cols * rows];
        for (index, corners) in triangles.iter().enumerate() {
            let (low_x, high_x) =
                corners.iter().fold((f32::MAX, f32::MIN), |(l, h), corner| (l.min(corner[0]), h.max(corner[0])));
            let (low_z, high_z) =
                corners.iter().fold((f32::MAX, f32::MIN), |(l, h), corner| (l.min(corner[2]), h.max(corner[2])));
            let column = |x: f32| (((x - low[0]) / cell).floor() as isize).clamp(0, cols as isize - 1) as usize;
            let row = |z: f32| (((z - low[1]) / cell).floor() as isize).clamp(0, rows as isize - 1) as usize;
            for row_index in row(low_z)..=row(high_z) {
                for column_index in column(low_x)..=column(high_x) {
                    cells[row_index * cols + column_index].push(index as u32);
                }
            }
        }
        Some(Field { origin: low, cell, cols, rows, cells, triangles })
    }

    /// The cells a side of the grid holds, for the log: a stage split too coarsely finds no surface.
    pub fn grid(&self) -> (usize, usize, f32) {
        (self.cols, self.rows, self.cell)
    }

    /// The surface at `(x, z)` nearest to `near`, as its height and its upward normal.
    ///
    /// "Nearest to `near`" rather than "the highest": a road that passes under a bridge must not lift the car onto the
    /// bridge. Triangles that stand on edge have no footprint in x/z and are skipped, so a wall is not a surface.
    pub fn at(&self, x: f32, z: f32, near: f32) -> Option<(f32, [f32; 3])> {
        if !x.is_finite() || !z.is_finite() {
            return None;
        }
        let column = ((x - self.origin[0]) / self.cell).floor();
        let row = ((z - self.origin[1]) / self.cell).floor();
        if !(0.0..self.cols as f32).contains(&column) || !(0.0..self.rows as f32).contains(&row) {
            return None;
        }
        let mut best: Option<(f32, [f32; 3])> = None;
        for index in &self.cells[row as usize * self.cols + column as usize] {
            let Some((height, normal)) = self.hit(&self.triangles[*index as usize], x, z) else { continue };
            if best.is_none_or(|(current, _)| (height - near).abs() < (current - near).abs()) {
                best = Some((height, normal));
            }
        }
        best
    }

    /// Where the ray straight down at `(x, z)` meets the triangle, and the triangle's upward normal.
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // `!(x > 0.0)` is the NaN guard, and it reads as one
    fn hit(&self, corners: &[[f32; 3]; 3], x: f32, z: f32) -> Option<(f32, [f32; 3])> {
        let [a, b, c] = *corners;
        // The barycentric weights of (x, z) in the triangle's x/z projection.
        let denominator = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
        if denominator.abs() < 1e-6 {
            return None;
        }
        let u = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / denominator;
        let v = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / denominator;
        let w = 1.0 - u - v;
        if u < -1e-4 || v < -1e-4 || w < -1e-4 {
            return None;
        }
        let height = u * a[1] + v * b[1] + w * c[1];
        if !height.is_finite() {
            return None;
        }
        let edge1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let edge2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let mut normal = [
            edge1[1] * edge2[2] - edge1[2] * edge2[1],
            edge1[2] * edge2[0] - edge1[0] * edge2[2],
            edge1[0] * edge2[1] - edge1[1] * edge2[0],
        ];
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if !(length > 0.0) || !length.is_finite() {
            return None;
        }
        for value in &mut normal {
            *value /= length;
        }
        // A stage's winding is not reliable (the renderer shades both sides): an upward normal is the one a car stands on.
        if normal[1] < 0.0 {
            for value in &mut normal {
                *value = -*value;
            }
        }
        Some((height, normal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stage of one quad from (0, y, 0) to (10, y, 10), its two triangles.
    fn quad(y: f32) -> Drawable {
        Drawable {
            positions: vec![[0.0, y, 0.0], [10.0, y, 0.0], [10.0, y, 10.0], [0.0, y, 10.0]],
            uvs: vec![[0.0, 0.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            materials: vec![1, 1],
            ..Drawable::default()
        }
    }

    #[test]
    fn a_flat_stage_is_found_at_its_height() {
        let field = Field::build(&quad(2.0)).expect("a quad is a surface");
        let (height, normal) = field.at(5.0, 5.0, 0.0).expect("the middle of the quad is on it");
        assert_eq!(height, 2.0);
        assert_eq!(normal, [0.0, 1.0, 0.0], "flat ground stands up");
        assert!(field.at(-1.0, 5.0, 0.0).is_none(), "past the edge is no surface");
        assert!(field.at(20.0, 20.0, 0.0).is_none(), "and past the grid is none either");
    }

    #[test]
    fn a_slope_leans_its_normal_the_way_it_rises() {
        // A quad rising 10 m over 10 m in x: its surface faces up and towards -x.
        let mut geometry = quad(0.0);
        geometry.positions[1][1] = 10.0;
        geometry.positions[2][1] = 10.0;
        let field = Field::build(&geometry).expect("a slope is a surface");
        let (height, normal) = field.at(5.0, 5.0, 0.0).expect("the middle is on the slope");
        assert!((height - 5.0).abs() < 0.01, "halfway up is half the height: {height}");
        assert!(normal[1] > 0.0, "the normal points up: {normal:?}");
        assert!(normal[0] < -0.5, "and away from the rise: {normal:?}");
    }

    #[test]
    fn the_surface_nearest_the_car_is_the_one_it_stands_on() {
        // Two floors, 10 m apart in y, over the same footprint: a car on the lower one stays on it.
        let mut geometry = quad(0.0);
        let upper = quad(10.0);
        let offset = geometry.positions.len() as u32;
        geometry.positions.extend(upper.positions.clone());
        geometry.uvs.extend(upper.uvs.clone());
        geometry.indices.extend(upper.indices.iter().map(|index| index + offset));
        geometry.materials.extend(upper.materials.clone());
        let field = Field::build(&geometry).expect("two floors are a surface");
        let (low, _) = field.at(5.0, 5.0, 0.5).expect("the lower floor is under a car near it");
        let (high, _) = field.at(5.0, 5.0, 9.5).expect("the upper floor is under a car near it");
        assert_eq!(low, 0.0);
        assert_eq!(high, 10.0);
    }

    #[test]
    fn a_wall_has_no_footprint_and_is_no_surface() {
        // A triangle standing on edge along z: it has no area in x/z, so a car does not stand on it.
        let geometry = Drawable {
            positions: vec![[5.0, 0.0, 0.0], [5.0, 10.0, 0.0], [5.0, 10.0, 10.0]],
            uvs: vec![[0.0, 0.0]; 3],
            indices: vec![0, 1, 2],
            materials: vec![1],
            ..Drawable::default()
        };
        let field = Field::build(&geometry).expect("the grid still exists");
        assert!(field.at(5.0, 5.0, 5.0).is_none(), "a wall is not a floor");
    }

    #[test]
    fn a_stage_with_no_triangles_has_no_field() {
        assert!(Field::build(&Drawable::default()).is_none());
    }
}
