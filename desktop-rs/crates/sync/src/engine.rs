// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SyncEngine`: this device appends its operations to its own files in the shared place and reads everyone else's. It
//! never writes outside its own folder. Which file is read first doesn't matter, as the later write wins anyway.

use blossom_library::op::now_ms;
use blossom_library::{Library, Opener};

use crate::backends::Backend;
use crate::codec::{self, DEVICES, Line, Manifest, SEGMENT_MAX_BYTES, Segment};
use crate::{Error, Result, other};

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub pushed: usize,
    pub pulled: usize,
    /// Every device with files there, this one too.
    pub devices: Vec<Manifest>,
    pub errors: Vec<String>,
}

pub struct Engine {
    pub backend: Box<dyn Backend>,
    pub library: Opener,
    pub device: String,
    pub name: String,
    pub segment_max: usize,
}

impl Engine {
    pub fn new(backend: Box<dyn Backend>, library: Opener, device: &str, name: &str) -> Self {
        Self { backend, library, device: device.into(), name: name.into(), segment_max: SEGMENT_MAX_BYTES }
    }

    pub fn sync(&self) -> Report {
        let mut report = Report::default();
        let mut library = match self.library.open() {
            Ok(library) => library,
            Err(e) => {
                report.errors.push(e.to_string());
                return report;
            }
        };
        match self.push(&library) {
            Ok(pushed) => report.pushed = pushed,
            Err(e) => report.errors.push(format!("push: {e}")),
        }
        if let Err(e) = self.pull(&mut library, &mut report) {
            report.errors.push(format!("pull: {e}"));
        }
        report
    }

    fn read(&self, path: &str) -> Result<String> {
        String::from_utf8(self.backend.read(path)?).map_err(other)
    }

    fn read_manifest(&self, path: &str) -> Result<Manifest> {
        serde_json::from_str(&self.read(path)?).map_err(other)
    }

    fn write(&self, segment: Segment, text: &str) -> Result<Segment> {
        self.backend.write(&codec::segment(&self.device, segment.index), text.as_bytes())?;
        Ok(Segment { bytes: text.len() as i64, ..segment })
    }

    /// Appends what is new to the newest file, or to further ones when that is full. The manifest comes last.
    fn push(&self, library: &Library) -> Result<usize> {
        let mut manifest = self.read_manifest(&codec::manifest(&self.device)).unwrap_or_else(|_| Manifest {
            device_id: self.device.clone(),
            device_name: self.name.clone(),
            segments: Vec::new(),
            last_seq: 0,
            updated_at: 0,
        });
        let fresh = library.operations_since(&self.device, manifest.last_seq)?;
        if fresh.is_empty() && manifest.device_name == self.name && !manifest.segments.is_empty() {
            return Ok(0);
        }
        if let Some(first) = fresh.first() {
            // Goes on in the last file as long as there is room for another line.
            let last = manifest.segments.pop();
            let mut text = last.as_ref().map(|last| self.read(&codec::segment(&self.device, last.index))).transpose()?.unwrap_or_default();
            let mut current = last.unwrap_or(Segment { index: 0, bytes: 0, first_seq: first.seq, last_seq: 0 });
            for operation in &fresh {
                let line = codec::encode(operation) + "\n";
                if !text.is_empty() && text.len() + line.len() > self.segment_max {
                    let next = Segment { index: current.index + 1, bytes: 0, first_seq: operation.seq, last_seq: 0 };
                    // The file may have been full before.
                    manifest.segments.push(if current.last_seq >= first.seq { self.write(current, &text)? } else { current });
                    current = next;
                    text.clear();
                }
                text += &line;
                current.last_seq = operation.seq;
            }
            manifest.segments.push(self.write(current, &text)?);
        }
        manifest.last_seq = fresh.last().map_or(manifest.last_seq, |op| op.seq);
        manifest.device_name.clone_from(&self.name);
        manifest.updated_at = now_ms();
        self.backend.write(&codec::manifest(&self.device), &serde_json::to_vec(&manifest).map_err(other)?)?;
        Ok(fresh.len())
    }

    fn pull(&self, library: &mut Library, report: &mut Report) -> Result<()> {
        let known = library.known_devices()?;
        for path in self.backend.list(DEVICES)?.into_iter().filter(|path| path.ends_with("/manifest.json")) {
            match self.read_manifest(&path) {
                Ok(manifest) => report.devices.push(manifest),
                Err(Error::SignIn) => return Err(Error::SignIn),
                Err(_) => report.errors.push(format!("{path}: unreadable manifest")),
            }
        }
        for manifest in report.devices.iter().filter(|manifest| manifest.device_id != self.device) {
            let have = known.get(&manifest.device_id).copied().unwrap_or(0);
            for segment in manifest.segments.iter().filter(|segment| segment.last_seq > have) {
                let path = codec::segment(&manifest.device_id, segment.index);
                // Without this file those after it are of no use. The next sync tries again.
                let Ok(text) = self.read(&path) else {
                    report.errors.push(format!("{path}: unreadable"));
                    break;
                };
                let mut operations = Vec::new();
                for (n, line) in (1..).zip(text.lines().filter(|line| !line.trim().is_empty())) {
                    match codec::decode(line) {
                        Line::Known(op) if op.seq > have && op.device_id == manifest.device_id => operations.push(*op),
                        // This device stops before what a newer blossom wrote.
                        Line::Known(_) | Line::Unknown => {}
                        Line::Corrupt(e) => report.errors.push(format!("{path}:{n}: {e}")),
                    }
                }
                report.pulled += library.receive(operations)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    use blossom_library::NewEntry;

    use super::*;
    use crate::testing::{Device, Dice, Memory, random_edits, snapshot, track};

    fn engine(device: &Device, shared: &Arc<Memory>) -> Engine {
        Engine::new(Box::new(shared.clone()), device.library.opener().unwrap(), &device.id, &format!("Device {}", device.id))
    }

    #[test]
    fn three_devices_come_to_the_same() {
        let shared = Arc::new(Memory::default());
        let mut devices = ["A", "B", "C"].map(Device::new);
        let mut dice = Dice(7);
        devices.iter_mut().for_each(|device| random_edits(device, &mut dice, 60));
        for _ in 0..2 {
            devices.iter().for_each(|device| assert!(engine(device, &shared).sync().errors.is_empty()));
        }
        let all = devices.each_ref().map(snapshot);
        assert!(!all[0].0.is_empty() && all[0] == all[1] && all[0] == all[2]);
        // Each wrote only its own files.
        let writes = shared.writes.lock().unwrap().len();
        random_edits(&mut devices[0], &mut dice, 10);
        engine(&devices[0], &shared).sync();
        assert!(shared.writes.lock().unwrap()[writes..].iter().all(|path| path.starts_with("blossom/v1/devices/A/")));
    }

    #[test]
    fn two_weeks_offline_take_one_round() {
        let shared = Arc::new(Memory::default());
        let mut devices = ["A", "B", "C"].map(Device::new);
        let mut dice = Dice(11);
        random_edits(&mut devices[0], &mut dice, 30);
        random_edits(&mut devices[1], &mut dice, 30);
        [0, 1, 0].into_iter().for_each(|i| _ = engine(&devices[i], &shared).sync());
        devices[2].clock.fetch_add(14 * 86_400_000, Relaxed);
        random_edits(&mut devices[2], &mut dice, 500);
        [2, 0, 1].into_iter().for_each(|i| _ = engine(&devices[i], &shared).sync());
        let all = devices.each_ref().map(snapshot);
        assert!(all[0] == all[2] && all[1] == all[2]);
    }

    /// Fails to read one file, once.
    struct Flaky(Arc<Memory>, String, AtomicBool);

    impl Backend for Flaky {
        fn list(&self, prefix: &str) -> Result<Vec<String>> {
            self.0.list(prefix)
        }
        fn read(&self, path: &str) -> Result<Vec<u8>> {
            if path == self.1 && !self.2.swap(true, Relaxed) { Err(Error::Other("429 Too Many Requests".into())) } else { self.0.read(path) }
        }
        fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
            self.0.write(path, bytes)
        }
    }

    #[test]
    fn an_unreadable_file_is_fetched_again_later() {
        let shared = Arc::new(Memory::default());
        let (a, mut b) = (Device::new("A"), Device::new("B"));
        (0..12).for_each(|n| b.library.like(track(n)).unwrap());
        Engine { segment_max: 600, ..engine(&b, &shared) }.sync();
        assert!(shared.files.lock().unwrap().keys().filter(|path| path.starts_with("blossom/v1/devices/B/ops-")).count() >= 3);
        let flaky = Engine { backend: Box::new(Flaky(shared.clone(), codec::segment("B", 0), false.into())), ..engine(&a, &shared) };
        assert_eq!(flaky.sync().errors, ["blossom/v1/devices/B/ops-0.jsonl: unreadable"]);
        assert!(flaky.sync().errors.is_empty());
        assert_eq!(a.library.liked().unwrap().len(), 12);
    }

    #[test]
    fn a_broken_line_is_skipped_and_reported() {
        let shared = Arc::new(Memory::default());
        let (a, mut b) = (Device::new("A"), Device::new("B"));
        let id = b.library.create_playlist("From B", None, None).unwrap();
        b.library.add_entries(&id, (1..6).map(track).map(NewEntry::from).collect(), None).unwrap();
        engine(&b, &shared).sync();
        let path = codec::segment("B", 0);
        let mut lines: Vec<String> = shared.text(&path).lines().map(str::to_owned).collect();
        lines.insert(3, "{\"v\":1,\"opId\":\"broken\",".into());
        shared.write(&path, (lines.join("\n") + "\n").as_bytes()).unwrap();
        let report = engine(&a, &shared).sync();
        assert_eq!((report.errors.len(), report.pulled), (1, 6), "{:?}", report.errors);
        assert!(report.errors[0].starts_with("blossom/v1/devices/B/ops-0.jsonl:4: "));
        assert_eq!(a.library.playlist(&id).unwrap().unwrap().entries.len(), 5);
    }

    #[test]
    fn a_full_file_is_followed_by_another() {
        let shared = Arc::new(Memory::default());
        let (mut a, b) = (Device::new("A"), Device::new("B"));
        for round in 0..3 {
            (round * 20..(round + 1) * 20).for_each(|n| a.library.like(track(n)).unwrap());
            assert_eq!(Engine { segment_max: 4_000, ..engine(&a, &shared) }.sync().pushed, 20);
        }
        let manifest: Manifest = serde_json::from_str(&shared.text(&codec::manifest("A"))).unwrap();
        assert!(manifest.segments.len() > 1 && manifest.last_seq == 60);
        let mut next = 1;
        for segment in &manifest.segments {
            let text = shared.text(&codec::segment("A", segment.index));
            let operations = codec::known(&text);
            assert_eq!((segment.bytes, segment.first_seq, segment.last_seq), (text.len() as i64, next, operations.last().unwrap().seq));
            assert!(text.len() <= 4_000);
            next = segment.last_seq + 1;
        }
        engine(&b, &shared).sync();
        assert_eq!(b.library.liked().unwrap().len(), 60);
        // Nothing new writes nothing, and a new name only the manifest.
        shared.writes.lock().unwrap().clear();
        engine(&a, &shared).sync();
        assert!(shared.writes.lock().unwrap().is_empty());
        Engine { name: "Desk".into(), ..engine(&a, &shared) }.sync();
        assert_eq!(*shared.writes.lock().unwrap(), [codec::manifest("A")]);
    }

    #[test]
    fn settings_of_one_device_stay_there() {
        let shared = Arc::new(Memory::default());
        let (a, mut b) = (Device::new("A"), Device::new("B"));
        for (key, value) in [("ui.theme", "\"LIGHT\""), ("local.folders", "[\"/home/b/Music\"]"), ("ui.glass", "\"OFF\"")] {
            b.library.change_setting(key, value.into()).unwrap();
        }
        engine(&b, &shared).sync();
        engine(&a, &shared).sync();
        assert_eq!(["ui.theme", "local.folders", "ui.glass"].map(|key| a.library.setting(key).unwrap()), [Some("\"LIGHT\"".into()), None, None]);
    }
}
