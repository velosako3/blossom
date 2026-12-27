// SPDX-License-Identifier: AGPL-3.0-or-later
//! `EqPreset.kt`: the equalizer as it is stored.

/// Hz.
pub const BANDS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
/// The loudest and, negated, the quietest a band goes, in dB.
pub const LIMIT: f32 = 12.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Flat,
    BassBoost,
    TrebleBoost,
    Vocal,
    Rock,
    Pop,
    Electronic,
    HipHop,
    Acoustic,
    /// The user's own bands.
    Custom,
}

impl Preset {
    pub const ALL: [Self; 10] = [
        Self::Flat, Self::BassBoost, Self::TrebleBoost, Self::Vocal, Self::Rock, Self::Pop, Self::Electronic, Self::HipHop, Self::Acoustic, Self::Custom,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Flat => "FLAT",
            Self::BassBoost => "BASS_BOOST",
            Self::TrebleBoost => "TREBLE_BOOST",
            Self::Vocal => "VOCAL",
            Self::Rock => "ROCK",
            Self::Pop => "POP",
            Self::Electronic => "ELECTRONIC",
            Self::HipHop => "HIP_HOP",
            Self::Acoustic => "ACOUSTIC",
            Self::Custom => "CUSTOM",
        }
    }

    fn gains(self) -> [f32; 10] {
        match self {
            Self::Flat | Self::Custom => [0.0; 10],
            Self::BassBoost => [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Self::TrebleBoost => [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0],
            Self::Vocal => [-2.0, -2.0, -1.0, 1.0, 3.0, 4.0, 3.0, 1.0, 0.0, -1.0],
            Self::Rock => [5.0, 4.0, 2.0, -1.0, -2.0, -1.0, 1.0, 3.0, 4.0, 5.0],
            Self::Pop => [-1.0, 1.0, 3.0, 4.0, 3.0, 1.0, -1.0, -1.0, 1.0, 2.0],
            Self::Electronic => [5.0, 4.0, 1.0, 0.0, -2.0, 1.0, 0.0, 1.0, 4.0, 5.0],
            Self::HipHop => [5.0, 4.0, 2.0, 3.0, -1.0, -1.0, 1.0, -1.0, 2.0, 3.0],
            Self::Acoustic => [4.0, 3.0, 2.0, 1.0, 1.0, 1.0, 2.0, 3.0, 3.0, 2.0],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EqSettings {
    pub enabled: bool,
    pub preset: Preset,
    pub gains: [f32; 10],
    pub preamp: f32,
}

impl EqSettings {
    pub fn choose(self, preset: Preset) -> Self {
        Self { preset, gains: if preset == Preset::Custom { self.gains } else { preset.gains() }, ..self }
    }

    pub fn set_band(mut self, band: usize, db: f32) -> Self {
        self.preset = Preset::Custom;
        self.gains[band] = db.clamp(-LIMIT, LIMIT);
        self
    }

    /// `on;ROCK;5.0,4.0,…;0.0`, as Kotlin writes its numbers.
    pub fn encode(&self) -> String {
        let gains: Vec<String> = self.gains.iter().map(|gain| format!("{gain:?}")).collect();
        format!("{};{};{};{:?}", if self.enabled { "on" } else { "off" }, self.preset.name(), gains.join(","), self.preamp)
    }

    /// What isn't as [`Self::encode`] writes it is the equalizer turned off.
    pub fn decode(text: &str) -> Self {
        let number = |text: &str| text.trim().parse::<f32>().ok().filter(|n| !n.is_nan()).map(|n| n.clamp(-LIMIT, LIMIT));
        let read = || {
            let mut parts = text.split(';');
            let (on, preset, gains, preamp) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            let preset = Preset::ALL.into_iter().find(|p| p.name() == preset)?;
            let gains: Vec<f32> = gains.split(',').map(number).collect::<Option<_>>()?;
            Some(Self { enabled: on == "on", preset, gains: gains.try_into().ok()?, preamp: number(preamp)? })
        };
        read().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_what_it_and_the_kotlin_app_write() {
        let rock = EqSettings { enabled: true, preamp: -3.5, ..Default::default() }.choose(Preset::Rock);
        assert_eq!(rock.encode(), "on;ROCK;5.0,4.0,2.0,-1.0,-2.0,-1.0,1.0,3.0,4.0,5.0;-3.5");
        assert_eq!(EqSettings::decode(&rock.encode()), rock);
        for broken in ["", "on;ROCK;1,2;0", "on;NEW;0,0,0,0,0,0,0,0,0,0;0", "on;FLAT;x,0,0,0,0,0,0,0,0,0;0"] {
            assert_eq!(EqSettings::decode(broken), EqSettings::default(), "{broken}");
        }
        assert_eq!(EqSettings::decode("off;CUSTOM;99,0,0,0,0,0,0,0,0,0;-40").gains[0], 12.0);
    }

    #[test]
    fn moving_a_band_makes_it_custom_and_custom_keeps_the_bands() {
        let own = EqSettings::default().choose(Preset::Pop).set_band(3, 40.0);
        assert_eq!((own.preset, own.gains[3], own.gains[2]), (Preset::Custom, 12.0, 3.0));
        assert_eq!(own.choose(Preset::Custom), own);
        assert_eq!(own.choose(Preset::Flat).gains, [0.0; 10]);
    }
}
