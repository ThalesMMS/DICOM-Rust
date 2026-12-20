use super::{Lut, PaletteColorLut};
const LABELS: [(&str, &str); 8] = [
    ("HOT_IRON", "Hot Iron"),
    ("PET", "PET"),
    ("HOT_METAL_BLUE", "Hot Metal Blue"),
    ("PET_20_STEP", "PET 20 Step"),
    ("SPRING", "Spring"),
    ("SUMMER", "Summer"),
    ("FALL", "Fall"),
    ("WINTER", "Winter"),
];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StandardPalette(usize);
impl StandardPalette {
    pub fn lookup(uid: &str) -> Option<Self> {
        let index = uid
            .trim_matches([' ', '\0'])
            .strip_prefix("1.2.840.10008.1.5.")?;
        match index.as_bytes() {
            [digit @ b'1'..=b'8'] => Some(Self(usize::from(*digit - b'1'))),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        LABELS[self.0].0
    }
    pub fn name(self) -> &'static str {
        LABELS[self.0].1
    }
    pub fn table(self) -> PaletteColorLut {
        let [r, g, b] = match self.0 {
            0 => [
                ramp(&[(0, 0), (127, 254), (128, 255), (255, 255)]),
                ramp(&[(0, 0), (128, 0), (254, 252), (255, 255)]),
                ramp(&[(0, 0), (191, 0), (254, 252), (255, 255)]),
            ],
            1 => [
                ramp(&[
                    (0, 0),
                    (63, 0),
                    (64, 1),
                    (105, 83),
                    (107, 86),
                    (192, 255),
                    (255, 255),
                ]),
                ramp(&[
                    (0, 0),
                    (1, 2),
                    (62, 125),
                    (63, 128),
                    (64, 126),
                    (127, 1),
                    (128, 0),
                    (254, 252),
                    (255, 255),
                ]),
                ramp(&[
                    (0, 0),
                    (1, 1),
                    (128, 255),
                    (129, 252),
                    (192, 0),
                    (212, 80),
                    (213, 85),
                    (254, 250),
                    (255, 255),
                ]),
            ],
            2 => [
                ramp(&[
                    (0, 0),
                    (85, 0),
                    (102, 50),
                    (119, 90),
                    (153, 190),
                    (170, 255),
                    (255, 255),
                ]),
                ramp(&[(0, 0), (119, 0), (238, 224), (255, 255)]),
                ramp(&[
                    (0, 0),
                    (16, 31),
                    (34, 67),
                    (68, 133),
                    (84, 165),
                    (102, 200),
                    (119, 150),
                    (136, 50),
                    (153, 0),
                    (170, 0),
                    (238, 200),
                    (255, 255),
                ]),
            ],
            3 => steps(),
            4 => [
                vec![255; 256],
                ramp(&[(0, 0), (255, 255)]),
                ramp(&[(0, 255), (255, 0)]),
            ],
            5 => [
                vec![0; 256],
                ramp(&[(0, 255), (255, 128)]),
                ramp(&[(0, 0), (127, 0), (255, 254)]),
            ],
            6 => [vec![255; 256], ramp(&[(0, 255), (255, 0)]), vec![0; 256]],
            _ => [
                ramp(&[(0, 0), (127, 0), (255, 127)]),
                ramp(&[(0, 0), (255, 255)]),
                ramp(&[(0, 255), (255, 128)]),
            ],
        };
        let channel = |entries| {
            Some(Lut {
                entries,
                first_mapped: 0,
                bits_per_entry: 8,
                adjustments: Vec::new(),
            })
        };
        PaletteColorLut {
            red: channel(r),
            green: channel(g),
            blue: channel(b),
        }
    }
}
fn ramp(points: &[(u32, u32)]) -> Vec<u16> {
    let mut entries = Vec::with_capacity(256);
    for segment in points.windows(2) {
        let (x, lo) = segment[0];
        let (end, hi) = segment[1];
        let len = end - x;
        for i in 0..len {
            entries.push(((lo * (len - i) + hi * i + len / 2) / len) as u16);
        }
    }
    entries.push(points[points.len() - 1].1 as u16);
    entries
}
fn steps() -> [Vec<u16>; 3] {
    const PET: [u32; 20] = [
        0, 0x600050, 0x303050, 0x303070, 0x505080, 0x6060b0, 0x7070c0, 0x8080e0, 0x306030,
        0x309030, 0x50c050, 0x40e040, 0xe0e050, 0xd0d060, 0xd0b040, 0xd09000, 0xc06000, 0xb03000,
        0xff0000, 0xffffff,
    ];
    [16, 8, 0].map(|shift| {
        (0..256)
            .map(|i| ((PET[(20 * i + 10) / 256] >> shift) & 255) as u16)
            .collect()
    })
}
