//! Fast path for disjoint vertical bars. Layout, color and horizontal coverage
//! are constant until a bang, skin reload or zoom change invalidates the layer.
use super::{color, Canvas, Engine, Item, Section};

struct Column {
    key: String,
    x: usize,
    end: usize,
    y: f32,
    height: f32,
    flip: bool,
    solid: bool,
    argb: u32,
    // Premultiplied pixels for full rows including the two fractional edges.
    row: Vec<u32>,
}

pub(super) struct Layer {
    pub revision: u64,
    columns: Vec<Column>,
}

fn premultiply(argb: u32, coverage: f32) -> u32 {
    let alpha = ((argb >> 24) as f32 * coverage.clamp(0., 1.)).round() as u32;
    let channel = |shift: u32| (((argb >> shift) & 255) * alpha + 127) / 255;
    (alpha << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

impl Layer {
    pub(super) fn compile(
        e: &Engine,
        items: &[Item],
        global: &Section,
        scale: f32,
    ) -> Option<Self> {
        if !items.iter().any(|it| it.kind == "bar")
            || ["background", "solidcolor", "solidcolor2"]
                .iter()
                .any(|k| !global.get(k).is_empty())
        {
            return None;
        }
        // A hidden meter can also depend on a live section variable.
        if e.cfg
            .sections
            .iter()
            .filter(|s| !s.get("meter").is_empty())
            .any(|s| {
                s.resolved(&e.cfg.vars)
                    .values
                    .iter()
                    .any(|(k, v)| !k.ends_with("action") && v.contains('['))
            })
        {
            return None;
        }
        let mut columns = Vec::with_capacity(items.len());
        let mut budget = 8192usize;
        for item in items {
            let s = &item.s;
            let r = item.r;
            let solid =
                item.kind == "image" && item.image.is_empty() && s.get("measurename").is_empty();
            if !s.get("tooltiptext").is_empty()
                || !s.get("solidcolor2").is_empty()
                || (!solid
                    && (item.kind != "bar"
                        || !s.get("solidcolor").is_empty()
                        || !s.get("valueremainder").is_empty()
                        || s.get("barorientation").eq_ignore_ascii_case("horizontal")))
                || r.x < 0.
                || r.y < 0.
                || r.w <= 0.
                || r.h <= 0.
            {
                return None;
            }
            let argb = if solid {
                color(s.get("solidcolor"), 0)
            } else {
                color(s.get("barcolor"), 0xff00ff00)
            };
            let left = r.x * scale;
            let right = (r.x + r.w) * scale;
            let x = left.floor() as usize;
            let end = right.ceil() as usize;
            if end <= x {
                return None;
            }
            budget = budget.checked_sub(end - x)?;
            let row = (x..end)
                .map(|i| {
                    let coverage = right.min((i + 1) as f32) - left.max(i as f32);
                    premultiply(argb, coverage)
                })
                .collect();
            columns.push(Column {
                key: s.get("measurename").to_lowercase(),
                x,
                end,
                y: r.y * scale,
                height: r.h * scale,
                flip: s.yes("flip"),
                solid,
                argb,
                row,
            });
        }
        columns.sort_unstable_by_key(|c| c.x);
        if columns.windows(2).any(|w| w[0].end > w[1].x) {
            return None;
        }
        Some(Self {
            revision: e.revision,
            columns,
        })
    }

    pub(super) fn draw(&self, e: &Engine, canvas: &mut Canvas) {
        let stride = canvas.width as usize;
        let height = canvas.height as f32;
        let pixels = canvas.pixels();
        pixels.fill(0);
        for c in &self.columns {
            if c.x >= stride {
                continue;
            }
            let fraction = if c.solid {
                1.
            } else {
                e.data.get(&c.key).map_or(0., |v| v.ratio(v.raw) as f32)
            };
            let h = c.height * fraction;
            let top = if c.flip { c.y } else { c.y + c.height - h };
            let bottom = (top + h).min(height);
            if top >= bottom || h <= 0. {
                continue;
            }
            let count = c.row.len().min(stride - c.x);
            for y in top.floor() as usize..bottom.ceil() as usize {
                let start = y * stride + c.x;
                let row = &mut pixels[start..start + count];
                let coverage = bottom.min((y + 1) as f32) - top.max(y as f32);
                if coverage >= 1. {
                    row.copy_from_slice(&c.row[..count]);
                } else {
                    for (pixel, color) in row.iter_mut().zip(&c.row) {
                        let a = ((*color >> 24) as f32 * coverage).round() as u32;
                        *pixel = premultiply((c.argb & 0x00ff_ffff) | (a << 24), 1.);
                    }
                }
            }
        }
    }
}
