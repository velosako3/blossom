// SPDX-License-Identifier: AGPL-3.0-or-later
//! `m0-fixtures DIR`: writes the test covers.

use std::path::PathBuf;

use blossom_m0::covers;

fn main() -> std::io::Result<()> {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("usage: m0-fixtures DIR"));
    std::fs::create_dir_all(&dir)?;
    for i in 0..covers::COUNT {
        std::fs::write(dir.join(format!("cover_{i:03}.jpg")), covers::encode(i).as_bytes())?;
    }
    println!("{} covers in {}", covers::COUNT, dir.display());
    Ok(())
}
