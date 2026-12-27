// SPDX-License-Identifier: AGPL-3.0-or-later
//! `m0-diff REFERENCE_DIR DIR [MAP_DIR]`: compares every PNG in DIR with its namesake; exits with 1 if one fails.

use std::path::PathBuf;
use std::process::ExitCode;

use blossom_m0::compare::{Pixels, compare};
use skia_safe::EncodedImageFormat;

fn main() -> std::io::Result<ExitCode> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let (Some(reference), Some(dir)) = (args.first(), args.get(1)) else {
        eprintln!("usage: m0-diff REFERENCE_DIR DIR [MAP_DIR]");
        return Ok(ExitCode::from(2));
    };
    let mut names: Vec<_> = std::fs::read_dir(dir)?.map(|e| e.map(|e| e.file_name())).collect::<Result<_, _>>()?;
    names.retain(|n| n.to_string_lossy().ends_with(".png"));
    names.sort();
    let mut failed = names.is_empty();
    for name in names {
        let (d, map) = compare(&Pixels::load(&reference.join(&name))?, &Pixels::load(&dir.join(&name))?).map_err(std::io::Error::other)?;
        failed |= !d.passes();
        println!(
            "{:<34} {} mean {:.4} max {:.2} past-limit {:.4} % worst block {:.2} at {},{}",
            name.to_string_lossy(), if d.passes() { "pass" } else { "FAIL" }, d.mean, d.max, d.noticeable_share * 100.0, d.worst_block, d.worst_at.0, d.worst_at.1,
        );
        if let Some(maps) = args.get(2) {
            std::fs::create_dir_all(maps)?;
            std::fs::write(maps.join(&name), map.to_image().encode(None, EncodedImageFormat::PNG, None).expect("PNG").as_bytes())?;
        }
    }
    Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}
