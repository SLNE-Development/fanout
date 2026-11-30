//! Length fitting: make a song exactly N seconds long, ending on a bar line (with its outro).

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::song::{Section, SectionKind, Song, base_name};

struct Slot {
    orig: String,
    kind: SectionKind,
    bars: u32,
}

fn preference(kind: SectionKind) -> u8 {
    match kind {
        SectionKind::Drop | SectionKind::Chorus | SectionKind::Main => 0,
        SectionKind::Verse | SectionKind::Break | SectionKind::Bridge => 1,
        SectionKind::Build => 2,
        SectionKind::Intro | SectionKind::Outro => 3,
    }
}

/// Return a copy of `song` whose arrangement is exactly `seconds` long.
///
/// The bar count is chosen from the current tempo, sections are grown/shrunk (main parts first,
/// in steps of 4 bars where possible; intro and outro are kept), resized sections get names like
/// `drop_2` (they still match `play` keys and automation for `drop` and for their kind), and the
/// tempo is adjusted slightly so the last bar ends exactly at `seconds`. If the song has an outro
/// section, the result ends with it.
pub fn fit_length(song: &Song, seconds: f64) -> Result<Song> {
    if !(1.0..=3600.0).contains(&seconds) {
        return Err(Error::Invalid(
            "length must be between 1 and 3600 seconds".into(),
        ));
    }
    song.validate()?;
    let timeline = song.timeline()?;
    let mut slots: Vec<Slot> = timeline
        .iter()
        .map(|s| Slot {
            orig: s.name.clone(),
            kind: s.kind,
            bars: s.bars,
        })
        .collect();
    // End with the outro if there is one.
    if let Some(outro) = song.sections.iter().find(|s| s.kind == SectionKind::Outro)
        && slots.last().map(|s| s.kind) != Some(SectionKind::Outro)
    {
        slots.push(Slot {
            orig: outro.id().to_string(),
            kind: SectionKind::Outro,
            bars: outro.bars.min(4),
        });
    }
    let target = ((seconds * song.bpm as f64 / 240.0).round() as i64).max(1);
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 10_000 {
            break;
        }
        let total: i64 = slots.iter().map(|s| s.bars as i64).sum();
        let diff = target - total;
        if diff == 0 {
            break;
        }
        let last = slots.len().saturating_sub(1);
        if diff > 0 {
            // Grow the most preferred section that is currently the smallest of its class.
            let idx = (0..slots.len())
                .min_by_key(|&i| (preference(slots[i].kind), slots[i].bars, i))
                .expect("at least one slot");
            let step = if diff >= 4 { 4 } else { diff } as u32;
            slots[idx].bars += step;
        } else {
            let need = (-diff) as u32;
            let middle = |i: usize| (i != 0 && i != last) || slots.len() <= 2;
            let pick = (0..slots.len())
                .filter(|&i| middle(i) && slots[i].bars > 2)
                .max_by_key(|&i| {
                    (
                        slots[i].bars,
                        std::cmp::Reverse(preference(slots[i].kind)),
                        i,
                    )
                })
                .or_else(|| {
                    (0..slots.len())
                        .filter(|&i| slots[i].bars > 2)
                        .max_by_key(|&i| (slots[i].bars, i))
                });
            if let Some(i) = pick {
                let room = slots[i].bars - 2;
                let step = need.min(room).min(if need >= 4 { 4 } else { need });
                slots[i].bars -= step.max(1);
            } else if slots.len() > 2 {
                // Drop a middle section entirely.
                let i = (1..last)
                    .max_by_key(|&i| (preference(slots[i].kind), i))
                    .expect("middle exists");
                slots.remove(i);
            } else if let Some(s) = slots
                .iter_mut()
                .filter(|s| s.bars > 1)
                .max_by_key(|s| s.bars)
            {
                s.bars -= 1;
            } else if slots.len() > 1 {
                slots.remove(0);
            } else {
                break;
            }
        }
    }
    let total: u32 = slots.iter().map(|s| s.bars).sum();

    // Rebuild sections and arrangement.
    let mut out = song.clone();
    let orig: BTreeMap<&str, &Section> = song.sections.iter().map(|s| (s.id(), s)).collect();
    let mut sections: Vec<Section> = Vec::new();
    let mut variants: BTreeMap<(String, u32), String> = BTreeMap::new();
    let mut arrangement = Vec::new();
    for s in &slots {
        let o = orig[s.orig.as_str()];
        let name = if o.bars == s.bars {
            o.id().to_string()
        } else if let Some(n) = variants.get(&(s.orig.clone(), s.bars)) {
            n.clone()
        } else {
            let base = base_name(o.id()).to_string();
            let mut k = 2;
            let n = loop {
                let cand = format!("{base}_{k}");
                if !orig.contains_key(cand.as_str()) && !sections.iter().any(|x| x.id() == cand) {
                    break cand;
                }
                k += 1;
            };
            variants.insert((s.orig.clone(), s.bars), n.clone());
            n
        };
        if !sections.iter().any(|x| x.id() == name) {
            sections.push(Section {
                name: if name == o.kind.as_str() && o.name.is_empty() {
                    String::new()
                } else {
                    name.clone()
                },
                kind: o.kind,
                bars: s.bars,
            });
        }
        arrangement.push(name);
    }
    out.sections = sections;
    out.arrangement = arrangement;
    out.bpm = (total as f64 * 240.0 / seconds) as f32;
    out.validate()?;
    Ok(out)
}
