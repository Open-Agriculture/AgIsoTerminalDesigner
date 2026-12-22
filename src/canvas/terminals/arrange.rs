//! Pure layout of the terminal comparison. Positions are screen points from
//! the top left of the scrolled content; the zoom is points per terminal pixel.

use egui::{pos2, vec2, Pos2, Rect, Vec2};

pub(super) const MIN_ZOOM: f32 = 0.1;
pub(super) const MAX_ZOOM: f32 = 8.0;
/// Fitting never enlarges further than this; small galleries stay together.
const MAX_FIT_ZOOM: f32 = 3.0;
/// Below this zoom nothing is readable, so fitting only fits the width and
/// leaves the rest to vertical scrolling.
const MIN_FIT_ZOOM: f32 = 0.3;

const COLUMN_GAP: f32 = 28.0;
const ROW_GAP: f32 = 24.0;
const STAGE_GAP: f32 = 12.0;
/// Narrowest column that shows a caption without cutting off its dimensions.
const MIN_COLUMN_WIDTH: f32 = 240.0;

/// Points between designators, and above each one for its name.
const TILE_GAP: f32 = 10.0;
const TILE_LABEL: f32 = 16.0;
/// Narrowest designator column, so names stay readable at small zooms.
const MIN_TILE_WIDTH: f32 = 72.0;

/// What one stage shows, in terminal pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Content {
    /// A mask with its soft keys.
    Mask(Vec2),
    /// Designators in a grid, each below its name.
    Gallery {
        count: usize,
        columns: usize,
        designator: Vec2,
    },
}

impl Content {
    /// Size in points at `zoom`.
    pub fn size(self, zoom: f32) -> Vec2 {
        match self {
            Self::Mask(size) => size * zoom,
            Self::Gallery {
                count,
                columns,
                designator,
            } => {
                let last = (0..count)
                    .map(|index| tile_rect(index, columns, designator, zoom))
                    .reduce(|a, b| a.union(b));
                // The names of narrow designators are wider than the last column.
                let name = tile_label_width(designator, zoom) - designator.x * zoom;
                last.map_or(Vec2::ZERO, |rect| {
                    rect.max.to_vec2() * zoom + vec2(name, 0.0)
                })
            }
        }
    }
}

/// Designators per row of a gallery. The number is the same for every
/// terminal, so a designator is found at the same place everywhere: a square
/// grid, or as narrow as three when that puts all terminals side by side.
pub(super) fn gallery_columns(count: usize, terminals: usize, available_width: f32) -> usize {
    let terminals = terminals.max(1) as f32;
    let width = (available_width + COLUMN_GAP) / terminals - COLUMN_GAP;
    let side_by_side = ((width + TILE_GAP) / (MIN_TILE_WIDTH + TILE_GAP)).max(0.0) as usize;
    let square = (count as f32).sqrt().ceil() as usize;
    square.min(side_by_side.max(3)).max(1)
}

/// Position of a designator in its gallery, in whole terminal pixels.
pub(super) fn tile_rect(index: usize, columns: usize, designator: Vec2, zoom: f32) -> Rect {
    let pixels = |points: f32| (points / zoom).ceil();
    let pitch = vec2(
        designator.x.max(pixels(MIN_TILE_WIDTH)) + pixels(TILE_GAP),
        designator.y + pixels(TILE_LABEL + TILE_GAP),
    );
    let columns = columns.max(1);
    let cell = vec2((index % columns) as f32, (index / columns) as f32);
    let origin = cell * pitch + vec2(0.0, pixels(TILE_LABEL));
    Rect::from_min_size(origin.to_pos2(), designator)
}

/// Widest name above a designator, in points.
pub(super) fn tile_label_width(designator: Vec2, zoom: f32) -> f32 {
    (designator.x * zoom).max(MIN_TILE_WIDTH)
}

/// Heights in points of the text around the stages.
#[derive(Clone, Copy, Debug)]
pub(super) struct Metrics {
    pub caption: f32,
    pub stage_label: f32,
}

/// One terminal: its stages from top to bottom, then its details.
#[derive(Clone, Debug)]
pub(super) struct Column {
    pub stages: Vec<Content>,
    /// Height of the details below the stages, in points.
    pub details: f32,
}

impl Column {
    fn width(&self, zoom: f32) -> f32 {
        self.stages
            .iter()
            .map(|stage| stage.size(zoom).x)
            .fold(MIN_COLUMN_WIDTH, f32::max)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlacedStage {
    pub label: Rect,
    pub content: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlacedColumn {
    pub caption: Rect,
    pub stages: Vec<PlacedStage>,
    pub details: Rect,
}

impl PlacedColumn {
    pub fn rect(&self) -> Rect {
        self.caption.union(self.details)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Arrangement {
    pub zoom: f32,
    pub columns: Vec<PlacedColumn>,
    pub size: Vec2,
}

/// Place the terminals side by side, `per_row` in a row. Captions, stages and
/// details line up across a row.
pub(super) fn arrange(
    columns: &[Column],
    per_row: usize,
    metrics: Metrics,
    zoom: f32,
) -> Arrangement {
    let mut placed = Vec::with_capacity(columns.len());
    let mut size = Vec2::ZERO;
    let mut top = 0.0;
    for row in columns.chunks(per_row.max(1)) {
        if top > 0.0 {
            top += ROW_GAP;
        }
        let stage_count = row.iter().map(|c| c.stages.len()).max().unwrap_or(0);
        let stage_height = |index: usize| {
            row.iter()
                .filter_map(|column| column.stages.get(index))
                .map(|stage| stage.size(zoom).y)
                .fold(0.0, f32::max)
        };
        let mut stage_tops = Vec::with_capacity(stage_count);
        let mut y = top + metrics.caption;
        for index in 0..stage_count {
            stage_tops.push(y);
            y += metrics.stage_label + stage_height(index) + STAGE_GAP;
        }
        let mut left = 0.0;
        for column in row {
            let width = column.width(zoom);
            let stages = column.stages.iter().zip(&stage_tops);
            placed.push(PlacedColumn {
                caption: Rect::from_min_size(pos2(left, top), vec2(width, metrics.caption)),
                stages: stages
                    .map(|(stage, stage_top)| PlacedStage {
                        label: Rect::from_min_size(
                            pos2(left, *stage_top),
                            vec2(width, metrics.stage_label),
                        ),
                        content: Rect::from_min_size(
                            pos2(left, stage_top + metrics.stage_label),
                            stage.size(zoom),
                        ),
                    })
                    .collect(),
                details: Rect::from_min_size(pos2(left, y), vec2(width, column.details)),
            });
            left += width + COLUMN_GAP;
        }
        size.x = size.x.max(left - COLUMN_GAP);
        top = y + row.iter().map(|c| c.details).fold(0.0, f32::max);
    }
    size.y = top;
    Arrangement {
        zoom,
        columns: placed,
        size,
    }
}

/// The number of terminals per row and the zoom that show all of them as
/// large as possible within `available`. One row wins a tie. When that would
/// be unreadable, as many as possible stay side by side in the full width.
pub(super) fn fit(columns: &[Column], metrics: Metrics, available: Vec2) -> (usize, f32) {
    let options = |available: Vec2| {
        (1..=columns.len().max(1))
            .rev()
            .map(move |per_row| (per_row, fitting_zoom(columns, per_row, metrics, available)))
    };
    let largest = |best: (usize, f32), next: (usize, f32)| {
        if next.1 > best.1 {
            next
        } else {
            best
        }
    };
    let whole = options(available).reduce(largest).unwrap_or((1, 1.0));
    if whole.1 >= MIN_FIT_ZOOM {
        return whole;
    }
    let scrolled = vec2(available.x, f32::INFINITY);
    let (per_row, zoom) = options(scrolled)
        .find(|(_, zoom)| *zoom >= MIN_FIT_ZOOM)
        .or_else(|| options(scrolled).reduce(largest))
        .unwrap_or((1, 1.0));
    (per_row, zoom.min(1.0))
}

fn fitting_zoom(columns: &[Column], per_row: usize, metrics: Metrics, available: Vec2) -> f32 {
    let fits = |zoom| {
        let size = arrange(columns, per_row, metrics, zoom).size;
        size.x <= available.x && size.y <= available.y
    };
    if fits(MAX_FIT_ZOOM) {
        return MAX_FIT_ZOOM;
    }
    if !fits(MIN_ZOOM) {
        return MIN_ZOOM;
    }
    // `low` always fits, so rounding tiles to pixels cannot cause an overflow.
    let (mut low, mut high) = (MIN_ZOOM, MAX_FIT_ZOOM);
    for _ in 0..16 {
        let middle = (low + high) / 2.0;
        if fits(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// Where `point` moves when the arrangement is zoomed: it stays on the same
/// terminal pixel of the nearest stage.
pub(super) fn follow(point: Pos2, before: &Arrangement, after: &Arrangement) -> Pos2 {
    let stages = |arrangement: &Arrangement| -> Vec<Rect> {
        arrangement
            .columns
            .iter()
            .flat_map(|column| column.stages.iter().map(|stage| stage.content))
            .collect()
    };
    let nearest = stages(before)
        .into_iter()
        .zip(stages(after))
        .min_by(|(a, _), (b, _)| {
            a.distance_sq_to_pos(point)
                .total_cmp(&b.distance_sq_to_pos(point))
        });
    match nearest {
        Some((old, new)) => new.min + (point - old.min) * (after.zoom / before.zoom),
        None => point,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRICS: Metrics = Metrics {
        caption: 60.0,
        stage_label: 20.0,
    };

    /// AgIsoVirtualTerminal, Müller BASIC and AMATRON 3 masks with two
    /// columns of keys on the right.
    fn terminals(stages: usize) -> Vec<Column> {
        [(480.0, 60.0), (400.0, 120.0), (200.0, 60.0)]
            .map(|(mask, key)| Column {
                stages: vec![Content::Mask(vec2(mask + 16.0 + 2.0 * key, mask)); stages],
                details: 24.0,
            })
            .into()
    }

    #[test]
    fn native_pixels_show_one_terminal_pixel_per_point() {
        let arrangement = arrange(&terminals(1), 3, METRICS, 1.0);
        let content: Vec<_> = arrangement
            .columns
            .iter()
            .map(|column| column.stages[0].content)
            .collect();
        assert_eq!(content[0].size(), vec2(616.0, 480.0));
        assert_eq!(content[1].size(), vec2(656.0, 400.0));
        assert_eq!(content[2].size(), vec2(336.0, 200.0));
        assert_eq!(content[1].left(), 616.0 + COLUMN_GAP);
        assert!(content.iter().all(|rect| rect.top() == 80.0));
        assert_eq!(arrangement.size.x, 616.0 + 656.0 + 336.0 + 2.0 * COLUMN_GAP);
        assert_eq!(arrangement.size.y, 80.0 + 480.0 + STAGE_GAP + 24.0);
    }

    #[test]
    fn stages_and_details_line_up_across_a_row() {
        let arrangement = arrange(&terminals(2), 2, METRICS, 0.5);
        let [a, b, c] = arrangement.columns.as_slice() else {
            panic!("three terminals")
        };
        assert_eq!(a.stages[1].label.top(), b.stages[1].label.top());
        assert_eq!(a.stages[1].label.top(), 80.0 + 240.0 + STAGE_GAP);
        assert_eq!(a.details.top(), b.details.top());
        // The third terminal starts the next row, below everything in the first.
        assert_eq!(c.caption.left(), 0.0);
        assert_eq!(c.caption.top(), a.details.bottom() + ROW_GAP);
    }

    #[test]
    fn fitting_uses_as_many_rows_as_give_the_largest_masks() {
        let columns = terminals(1);
        let wide = vec2(1700.0, 600.0);
        let (per_row, zoom) = fit(&columns, METRICS, wide);
        assert_eq!(per_row, 3);
        let size = arrange(&columns, per_row, METRICS, zoom).size;
        assert!(size.x <= wide.x && size.y <= wide.y, "{size:?}");
        assert!(zoom > 0.98, "{zoom}");

        let tall = vec2(500.0, 1500.0);
        let (per_row, zoom) = fit(&columns, METRICS, tall);
        assert_eq!(per_row, 1);
        let size = arrange(&columns, per_row, METRICS, zoom).size;
        assert!(size.x <= tall.x && size.y <= tall.y, "{size:?}");
        assert!(zoom > 0.7, "{zoom}");
    }

    #[test]
    fn a_pane_too_small_for_everything_fits_the_width_and_scrolls_down() {
        let columns = terminals(2);
        let available = vec2(330.0, 200.0);
        let (per_row, zoom) = fit(&columns, METRICS, available);
        let size = arrange(&columns, per_row, METRICS, zoom).size;
        assert_eq!(per_row, 1);
        assert!((0.45..0.51).contains(&zoom), "{zoom}");
        assert!(size.x <= available.x && size.y > available.y);
        // Degenerate sizes of a collapsed pane stay finite.
        assert!(fit(&columns, METRICS, Vec2::ZERO).1 >= MIN_ZOOM);
        assert!(fit(&[], METRICS, available).1.is_finite());
    }

    #[test]
    fn gallery_tiles_keep_the_designator_size_and_never_overlap() {
        let designator = vec2(60.0, 47.0);
        for zoom in [0.1, 0.37, 1.0, 2.5, 8.0] {
            let tiles: Vec<_> = (0..7)
                .map(|index| tile_rect(index, 3, designator, zoom))
                .collect();
            for (index, tile) in tiles.iter().enumerate() {
                assert_eq!(tile.size(), designator);
                assert_eq!(tile.min, tile.min.round());
                // The name above it and its neighbours stay clear.
                assert!(tile.top() * zoom >= TILE_LABEL);
                assert!(tiles[..index].iter().all(|other| {
                    !other.intersects(*tile)
                        && (other.top() == tile.top()
                            || (tile.top() - other.bottom()) * zoom >= TILE_LABEL)
                }));
            }
            assert!((tiles[1].left() - tiles[0].left()) * zoom >= MIN_TILE_WIDTH);
            let size = Content::Gallery {
                count: 7,
                columns: 3,
                designator,
            }
            .size(zoom);
            let last_row = tiles[6].bottom() * zoom;
            let last_column = tiles[2].left() * zoom + tile_label_width(designator, zoom);
            assert!((size - vec2(last_column, last_row)).length() < 0.01);
        }
    }

    #[test]
    fn galleries_stay_square_unless_a_narrow_one_fits_side_by_side() {
        let columns = |count, terminals, width| gallery_columns(count, terminals, width);
        assert_eq!(
            [0, 1, 4, 5, 10].map(|count| columns(count, 1, 2000.0)),
            [1, 1, 2, 3, 4]
        );
        // 17 designators on three terminals in 1068 points: 337 each.
        assert_eq!(columns(17, 3, 1068.0), 4);
        assert_eq!(columns(17, 3, 2000.0), 5);
        // Too narrow for that anyway, down to a collapsed pane.
        assert_eq!(columns(17, 5, 600.0), 3);
        assert_eq!(columns(17, 3, -40.0), 3);
        let gallery = |designator| Column {
            stages: vec![
                Content::Gallery {
                    count: 17,
                    columns: 4,
                    designator,
                };
                2
            ],
            details: 24.0,
        };
        let terminals = [vec2(60.0, 60.0), vec2(120.0, 80.0), vec2(60.0, 47.0)].map(gallery);
        let (per_row, zoom) = fit(&terminals, METRICS, vec2(1068.0, 600.0));
        assert_eq!(per_row, 3);
        assert!((0.55..=1.0).contains(&zoom), "{zoom}");
    }

    #[test]
    fn zooming_keeps_the_pixel_under_the_pointer() {
        let columns = terminals(1);
        let before = arrange(&columns, 3, METRICS, 0.5);
        let after = arrange(&columns, 3, METRICS, 2.0);
        // Pixel (100, 40) of the second terminal.
        let point = before.columns[1].stages[0].content.min + vec2(50.0, 20.0);
        let moved = follow(point, &before, &after);
        assert_eq!(
            moved,
            after.columns[1].stages[0].content.min + vec2(200.0, 80.0)
        );
    }
}
