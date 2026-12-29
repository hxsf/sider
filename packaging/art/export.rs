//! One-time packaging artwork. All geometry is shared with the window mark.
#[path = "../../native/brand.rs"]
mod brand;
use std::{fs, path::Path};

fn image(side: u32, padded: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut png = png::Encoder::new(&mut bytes, side, side);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        let mut w = png.write_header().unwrap();
        w.write_image_data(&brand::rgba(side, padded)).unwrap();
    }
    bytes
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let sides = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut table = vec![0, 0, 1, 0, sides.len() as u8, 0];
    let mut data = Vec::new();
    for side in sides {
        let bytes = image(side, false);
        let offset = 6 + sides.len() * 16 + data.len();
        table.extend([side as u8, side as u8, 0, 0, 1, 0, 32, 0]);
        table.extend((bytes.len() as u32).to_le_bytes());
        table.extend((offset as u32).to_le_bytes());
        data.extend(bytes);
    }
    table.extend(data);
    fs::write(root.join("windows/Cliploom.ico"), table).unwrap();

    let mut icns = b"icns\0\0\0\0".to_vec();
    for (name, size) in [
        ("icp4", 16),
        ("icp5", 32),
        ("icp6", 64),
        ("ic07", 128),
        ("ic08", 256),
        ("ic09", 512),
        ("ic10", 1024),
        ("ic11", 32),
        ("ic12", 64),
        ("ic13", 256),
        ("ic14", 512),
    ] {
        let bytes = image(size, true);
        icns.extend(name.as_bytes());
        icns.extend(((bytes.len() + 8) as u32).to_be_bytes());
        icns.extend(bytes);
    }
    let total = icns.len() as u32;
    icns[4..8].copy_from_slice(&total.to_be_bytes());
    fs::write(root.join("macos/Cliploom.icns"), icns).unwrap();
    fs::write(root.join("art/mark.png"), image(128, false)).unwrap();
}
