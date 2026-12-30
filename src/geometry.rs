#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn capsule(width: i32, dpi: u32) -> Self {
        // Include 12 logical pixels on each side for refraction and shadow.
        let px = |n: i32| (n * dpi as i32 + 48) / 96;
        Self {
            x: width - px(318),
            y: px(67),
            w: px(164),
            h: px(88),
        }
    }

    pub fn overlaps(self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        self.x.max(left) < (self.x + self.w).min(right)
            && self.y.max(top) < (self.y + self.h).min(bottom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_reference_and_scales_margin() {
        let a = Area::capsule(1919, 96);
        assert_eq!(
            a,
            Area {
                x: 1601,
                y: 67,
                w: 164,
                h: 88
            }
        );
        assert_eq!(
            Area::capsule(1920, 144),
            Area {
                x: 1443,
                y: 101,
                w: 246,
                h: 132
            }
        );
    }

    #[test]
    fn only_changed_pixels_inside_sample_area_matter() {
        let r = Area {
            x: 100,
            y: 50,
            w: 164,
            h: 88,
        };
        assert!(r.overlaps(99, 40, 101, 55));
        assert!(r.overlaps(263, 137, 320, 150));
        assert!(!r.overlaps(20, 50, 100, 70));
        assert!(!r.overlaps(264, 60, 280, 85));
        assert!(!r.overlaps(101, 138, 120, 160));
        assert!(!r.overlaps(130, 100, 130, 121));
    }
}
