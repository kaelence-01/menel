//! Pure pixel-buffer comparison helpers for 32-bit BGRA buffers.

/// Bytes per pixel of the captured buffers.
pub const BPP: usize = 4;

/// Axis-aligned rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: usize,
    /// Top edge.
    pub y: usize,
    /// Width.
    pub w: usize,
    /// Height.
    pub h: usize,
}

/// Bounding box of the pixels that differ between two equal-size buffers (`stride` bytes per
/// row, `width` x `height` pixels); `None` when they are identical.
pub fn bounding_box(
    a: &[u8],
    b: &[u8],
    width: usize,
    height: usize,
    stride: usize,
) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
    let mut found = false;
    for y in 0..height {
        let row = y * stride..y * stride + width * BPP;
        let (ra, rb) = (a.get(row.clone())?, b.get(row)?);
        if ra == rb {
            continue;
        }
        for (x, (pa, pb)) in ra.chunks_exact(BPP).zip(rb.chunks_exact(BPP)).enumerate() {
            if pa != pb {
                found = true;
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    found.then(|| Rect {
        x: x0,
        y: y0,
        w: x1 - x0 + 1,
        h: y1 - y0 + 1,
    })
}

/// Whether `rect` holds identical pixels in two buffers that share the same `stride`.
pub fn region_equal(a: &[u8], b: &[u8], stride: usize, rect: Rect) -> bool {
    (rect.y..rect.y + rect.h).all(|y| {
        let row = y * stride + rect.x * BPP..y * stride + (rect.x + rect.w) * BPP;
        matches!((a.get(row.clone()), b.get(row)), (Some(ra), Some(rb)) if ra == rb)
    })
}

/// Grows `rect` by `pad` pixels on every side, clamped to a `width` x `height` area.
pub fn pad_clamp(rect: Rect, pad: usize, width: usize, height: usize) -> Rect {
    let x = rect.x.saturating_sub(pad);
    let y = rect.y.saturating_sub(pad);
    let x1 = (rect.x + rect.w + pad).min(width);
    let y1 = (rect.y + rect.h + pad).min(height);
    Rect {
        x,
        y,
        w: x1 - x,
        h: y1 - y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 6;
    const H: usize = 5;

    fn blank() -> Vec<u8> {
        vec![0u8; W * H * BPP]
    }

    fn set(buf: &mut [u8], x: usize, y: usize) {
        buf[y * W * BPP + x * BPP] = 255;
    }

    #[test]
    fn identical_is_none() {
        assert_eq!(bounding_box(&blank(), &blank(), W, H, W * BPP), None);
    }

    #[test]
    fn single_pixel() {
        let mut b = blank();
        set(&mut b, 4, 3);
        let r = bounding_box(&blank(), &b, W, H, W * BPP).unwrap();
        assert_eq!(
            r,
            Rect {
                x: 4,
                y: 3,
                w: 1,
                h: 1
            }
        );
    }

    #[test]
    fn box_spans_extremes() {
        let mut b = blank();
        set(&mut b, 1, 0);
        set(&mut b, 3, 4);
        let r = bounding_box(&blank(), &b, W, H, W * BPP).unwrap();
        assert_eq!(
            r,
            Rect {
                x: 1,
                y: 0,
                w: 3,
                h: 5
            }
        );
    }

    #[test]
    fn stride_padding_is_ignored() {
        let stride = W * BPP + 8;
        let mut a = vec![0u8; stride * H];
        let b = a.clone();
        a[W * BPP + 2] = 9; // padding bytes of row 0
        assert_eq!(bounding_box(&a, &b, W, H, stride), None);
    }

    #[test]
    fn region_equality() {
        let mut b = blank();
        set(&mut b, 2, 2);
        let inside = Rect {
            x: 1,
            y: 1,
            w: 3,
            h: 3,
        };
        let outside = Rect {
            x: 3,
            y: 0,
            w: 3,
            h: 2,
        };
        assert!(!region_equal(&blank(), &b, W * BPP, inside));
        assert!(region_equal(&blank(), &b, W * BPP, outside));
    }

    #[test]
    fn padding_clamps_to_area() {
        let r = pad_clamp(
            Rect {
                x: 1,
                y: 0,
                w: 4,
                h: 5,
            },
            2,
            W,
            H,
        );
        assert_eq!(
            r,
            Rect {
                x: 0,
                y: 0,
                w: 6,
                h: 5
            }
        );
        let r = pad_clamp(
            Rect {
                x: 2,
                y: 2,
                w: 1,
                h: 1,
            },
            1,
            100,
            100,
        );
        assert_eq!(
            r,
            Rect {
                x: 1,
                y: 1,
                w: 3,
                h: 3
            }
        );
    }
}
