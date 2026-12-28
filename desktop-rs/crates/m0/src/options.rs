// SPDX-License-Identifier: AGPL-3.0-or-later
//! Command line of the M0 window.

use std::path::PathBuf;
use std::time::Duration;

use blossom_ui::glass::Quality;

pub const USAGE: &str = "\
blossom-m0 [--base URL] [options]
  --base URL          where /cover/N and /audio come from (see m0-server); without it, the covers and the track
                      next to this program are used
  --play              play the stream
  --covers N          cards in the grid (default 200)
  --sweep             scroll through the whole grid once
  --quality Q         off, reduced or full (default)
  --light             light theme
  --still             Reduce motion: the background rests and nothing is redrawn without a reason
  --size WxH          window size in pixels (default 1920x1080)
  --scale S           pixels per dp (default: the monitor's)
  --scroll DP         start scrolled
  --backend B         gl (default), raster, or on Windows angle
  --cover-cache-mb N  limit for covers (default 8)
  --gpu-cache-mb N    limit for Skia's own GPU resources (default: from the window)
  --log-every S       print statistics every S seconds
  --screenshot FILE   save a PNG once all covers in view have loaded, then quit
  --exit-after S      quit after S seconds";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Gl,
    #[cfg(windows)]
    Angle,
    Raster,
}

#[derive(Debug)]
pub struct Options {
    pub base: Option<String>,
    pub play: bool,
    pub covers: usize,
    pub sweep: bool,
    pub quality: Quality,
    pub dark: bool,
    pub still: bool,
    pub size: (u32, u32),
    pub scale: Option<f32>,
    pub scroll: f32,
    pub backend: Backend,
    pub cover_cache: usize,
    pub gpu_cache: Option<usize>,
    pub log_every: Option<Duration>,
    pub screenshot: Option<PathBuf>,
    pub exit_after: Option<Duration>,
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        const MB: usize = 1024 * 1024;
        let mut options = Self {
            base: None,
            play: false,
            covers: 200,
            sweep: false,
            quality: Quality::Full,
            dark: true,
            still: false,
            size: (1920, 1080),
            scale: None,
            scroll: 0.0,
            backend: Backend::Gl,
            cover_cache: 8 * MB,
            gpu_cache: None,
            log_every: None,
            screenshot: None,
            exit_after: None,
        };
        let mut args = args.into_iter().peekable();
        if args.peek().is_none() {
            // Started by double click: everything the scene can do.
            options.play = true;
            options.covers = 1_000;
        }
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--base" => options.base = Some(value()?),
                "--play" => options.play = true,
                "--covers" => options.covers = number(&value()?)?,
                "--sweep" => options.sweep = true,
                "--quality" => {
                    options.quality = match value()?.as_str() {
                        "off" => Quality::Off,
                        "reduced" => Quality::Reduced,
                        "full" => Quality::Full,
                        other => return Err(format!("unknown quality {other}")),
                    }
                }
                "--light" => options.dark = false,
                "--still" => options.still = true,
                "--size" => {
                    let size = value()?;
                    let (w, h) = size.split_once('x').ok_or("--size wants WxH")?;
                    options.size = (number(w)?, number(h)?);
                }
                "--scale" => options.scale = Some(number(&value()?)?),
                "--scroll" => options.scroll = number(&value()?)?,
                "--backend" => {
                    options.backend = match value()?.as_str() {
                        "gl" => Backend::Gl,
                        #[cfg(windows)]
                        "angle" => Backend::Angle,
                        "raster" => Backend::Raster,
                        other => return Err(format!("unknown backend {other}")),
                    }
                }
                "--cover-cache-mb" => options.cover_cache = number::<usize>(&value()?)? * MB,
                "--gpu-cache-mb" => options.gpu_cache = Some(number::<usize>(&value()?)? * MB),
                "--log-every" => options.log_every = Some(Duration::from_secs(number(&value()?)?)),
                "--screenshot" => options.screenshot = Some(value()?.into()),
                "--exit-after" => options.exit_after = Some(Duration::from_secs(number(&value()?)?)),
                other => return Err(format!("unknown option {other}")),
            }
        }
        Ok(options)
    }
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("{text} is not a valid number"))
}
