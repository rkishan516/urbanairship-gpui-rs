//! Pictures for the fixtures, painted on request so that no binary file has to be checked in.

type Rgb = [u8; 3];

struct Painting {
    name: &'static str,
    size: (u32, u32),
    top_left: Rgb,
    bottom_right: Rgb,
    disc: Rgb,
}

const PAINTINGS: &[Painting] = &[
    Painting {
        name: "harbor.png",
        size: (800, 450),
        top_left: [0x0b, 0x3c, 0x5d],
        bottom_right: [0x32, 0x8c, 0xc1],
        disc: [0xf2, 0xc1, 0x4e],
    },
    Painting {
        name: "orchard.png",
        size: (800, 450),
        top_left: [0x1f, 0x4d, 0x2b],
        bottom_right: [0x8c, 0xb3, 0x69],
        disc: [0xf4, 0xe2, 0x85],
    },
    Painting {
        name: "dusk.png",
        size: (800, 450),
        top_left: [0x3b, 0x1f, 0x4f],
        bottom_right: [0xe0, 0x7a, 0x5f],
        disc: [0xff, 0xe8, 0xd6],
    },
    Painting {
        name: "thumbnail.png",
        size: (240, 240),
        top_left: [0xe0, 0x7a, 0x5f],
        bottom_right: [0x3d, 0x40, 0x5b],
        disc: [0xf4, 0xf1, 0xde],
    },
    Painting {
        name: "icon.png",
        size: (96, 96),
        top_left: [0x32, 0x8c, 0xc1],
        bottom_right: [0x0b, 0x3c, 0x5d],
        disc: [0xff, 0xff, 0xff],
    },
];

pub fn png(name: &str) -> Option<Vec<u8>> {
    PAINTINGS
        .iter()
        .find(|painting| painting.name == name)?
        .encode()
        .ok()
}

impl Painting {
    fn encode(&self) -> Result<Vec<u8>, png::EncodingError> {
        let (width, height) = self.size;
        let pixels: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| self.color_at(x, y)))
            .collect();
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
        Ok(file)
    }

    /// A diagonal gradient behind a disc in the upper right third.
    fn color_at(&self, x: u32, y: u32) -> Rgb {
        let (width, height) = self.size;
        let radius = i64::from(height) / 6;
        let dx = i64::from(x) - i64::from(width) * 2 / 3;
        let dy = i64::from(y) - i64::from(height) / 3;
        if dx * dx + dy * dy <= radius * radius {
            return self.disc;
        }
        let along = (x + y) * 255 / (width + height);
        std::array::from_fn(|channel| {
            let from = u32::from(self.top_left[channel]) * (255 - along);
            let to = u32::from(self.bottom_right[channel]) * along;
            ((from + to) / 255) as u8
        })
    }
}
