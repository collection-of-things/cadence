//! Pictures of Now Playing's liquid field for real covers, as one sheet with a row for each cover
//! and a column for each moment:
//! `cargo run -p cadence-ambient --example liquid -- out.png COVER... [--at 0,8,16] [--size 1280x800]`

use cadence_ambient::{LiquidLook, liquid_picture};

fn main() -> Result<(), String> {
    let (mut out, mut covers, mut times, mut size) = (None, Vec::new(), vec![0.0_f64, 8.0, 16.0], [1280.0_f32, 800.0]);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--at" => {
                let list = args.next().ok_or("--at needs seconds")?;
                times = list.split(',').map(|at| at.parse().map_err(|_| format!("{at} is not a number"))).collect::<Result<_, _>>()?;
            }
            "--size" => {
                let given = args.next().ok_or("--size needs WIDTHxHEIGHT")?;
                let (w, h) = given.split_once('x').ok_or("--size needs WIDTHxHEIGHT")?;
                size = [w.parse().map_err(|_| "bad width")?, h.parse().map_err(|_| "bad height")?];
            }
            _ if out.is_none() => out = Some(arg),
            _ => covers.push(arg),
        }
    }
    let out = out.ok_or("where should the sheet go?")?;
    let mut sheet = image::RgbaImage::new(1, 1);
    for (row, path) in covers.iter().enumerate() {
        let bytes = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
        let tones = cadence_widgets::art::colors_of(&bytes).tones.ok_or_else(|| format!("{path} has no colours"))?;
        for (column, time) in times.iter().enumerate() {
            let (w, h, rgba) = liquid_picture(size, *time, LiquidLook::default(), tones)?;
            if row == 0 && column == 0 {
                sheet = image::RgbaImage::new(w * times.len() as u32, h * covers.len() as u32);
            }
            let picture = image::RgbaImage::from_raw(w, h, rgba).ok_or("short picture")?;
            image::imageops::replace(&mut sheet, &picture, i64::from(w) * column as i64, i64::from(h) * row as i64);
        }
    }
    sheet.save(&out).map_err(|error| error.to_string())
}
