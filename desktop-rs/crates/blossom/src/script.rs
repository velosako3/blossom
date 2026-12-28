// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lets `scripts/measure-app` use the app: the file that `BLOSSOM_SCRIPT` names says what to press, and when. One step
//! per line:
//!
//! ```text
//! wait SECONDS
//! size WIDTH HEIGHT      of the window, in pixels
//! press NAME             a button or row, by the name a screen reader would say
//! scroll SPEED SECONDS   the page in the middle, in dp per second; as far, but slower, where frames take long
//! say TEXT               and the window's size, to standard output
//! lose                   the graphics device, as when its driver is updated
//! memory TEXT            writes to the log what the memory goes to
//! quit
//! ```

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use blossom_shell::model::Message;
use blossom_ui::tree::{Tree, Wheel};
use blossom_window::memory;
use winit::dpi::PhysicalSize;
use winit::window::Window;

use crate::log;

/// How often a page is scrolled on.
const TICK: Duration = Duration::from_millis(16);
/// The longest step of scrolling, so that a slow computer doesn't jump past rows that were never seen.
const STRIDE: Duration = Duration::from_millis(50);
/// What isn't there yet may still be loading.
const PATIENCE: Duration = Duration::from_secs(20);

/// What the app has to do itself.
pub enum Next {
    GoOn,
    Lose,
    Quit,
}

pub struct Script {
    steps: VecDeque<String>,
    /// When the next step is due.
    pub at: Instant,
    /// When the step that is waited for was first tried.
    tried: Option<Instant>,
    scroll: Option<Scroll>,
}

struct Scroll {
    /// In pixels per second.
    speed: f32,
    last: Instant,
    left: Duration,
}

impl Script {
    pub fn from_environment() -> Option<Self> {
        let text = std::fs::read_to_string(std::env::var_os("BLOSSOM_SCRIPT")?).ok()?;
        let steps = text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect();
        Some(Self { steps, at: Instant::now(), tried: None, scroll: None })
    }

    /// Does what is due.
    pub fn go_on(&mut self, now: Instant, tree: &mut Tree<Message>, window: &Window) -> Result<Next, String> {
        while now >= self.at {
            if let Some(scroll) = &mut self.scroll {
                let step = (now - scroll.last).min(STRIDE).min(scroll.left);
                tree.wheel(Wheel::Pixels(-scroll.speed * step.as_secs_f32()));
                scroll.last = now;
                scroll.left -= step;
                self.at = now + TICK;
                self.scroll.take_if(|scroll| scroll.left.is_zero());
                break;
            }
            let Some(step) = self.steps.front() else { return Ok(Next::Quit) };
            let (what, with) = step.split_once(' ').unwrap_or((step, ""));
            let numbers: Vec<f32> = with.split(' ').filter_map(|word| word.parse().ok()).collect();
            match (what, &*numbers) {
                ("wait", &[seconds]) => self.at = now + Duration::from_secs_f32(seconds),
                ("size", &[width, height]) => _ = window.request_inner_size(PhysicalSize::new(width, height)),
                ("scroll", &[speed, seconds]) => {
                    let size = window.inner_size();
                    tree.pointer_moved(size.width as f32 / 2.0, size.height as f32 / 2.0);
                    self.scroll = Some(Scroll { speed: speed * tree.theme().scale, last: now, left: Duration::from_secs_f32(seconds) });
                }
                ("press", _) if !tree.press(with) => {
                    if now - *self.tried.get_or_insert(now) > PATIENCE {
                        return Err(format!("script: there is no \"{with}\""));
                    }
                    self.at = now + Duration::from_millis(100);
                    break;
                }
                ("press", _) => self.at = now + Duration::from_millis(100),
                ("say", _) => println!("{with} [{}x{}]", window.inner_size().width, window.inner_size().height),
                ("memory", _) => log::line(&format!("MEMORY {with}: {}", memory::report())),
                ("lose", _) => {
                    self.steps.pop_front();
                    return Ok(Next::Lose);
                }
                ("quit", _) => return Ok(Next::Quit),
                _ => return Err(format!("script: what is \"{step}\"?")),
            }
            self.tried = None;
            self.steps.pop_front();
        }
        Ok(Next::GoOn)
    }
}
