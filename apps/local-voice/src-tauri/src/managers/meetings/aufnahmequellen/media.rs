//! Metadaten direkt am geschuetzten Lese-Handle. Keine externen Programme,
//! keine Referenzen in Mediencontainern aufloesen.
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

type Daten = (Option<i64>, Option<u64>);

fn zeit(text: &str) -> Option<i64> {
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let iso = text.replace(' ', "T");
    if let Ok(dt) = DateTime::parse_from_rfc3339(&iso) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(dt) = DateTime::parse_from_str(&iso, "%Y-%m-%dT%H:%M:%S%.f%z") {
        return Some(dt.timestamp_millis());
    }
    let lokal = NaiveDateTime::parse_from_str(&iso, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    // In der ausgelassenen oder doppelten Stunde gibt es keinen eindeutigen Zeitpunkt.
    Local
        .from_local_datetime(&lokal)
        .single()
        .map(|t| t.timestamp_millis())
}

fn bytes<const N: usize>(f: &mut File) -> io::Result<[u8; N]> {
    let mut b = [0; N];
    f.read_exact(&mut b)?;
    Ok(b)
}

fn u32be(f: &mut File) -> io::Result<u32> {
    Ok(u32::from_be_bytes(bytes(f)?))
}

fn u64be(f: &mut File) -> io::Result<u64> {
    Ok(u64::from_be_bytes(bytes(f)?))
}

fn dauer(ticks: u64, rate: u32) -> Option<u64> {
    ticks.checked_mul(1000)?.checked_div(u64::from(rate))
}

fn mvhd(f: &mut File, rest: u64) -> io::Result<Daten> {
    let version = u32be(f)? >> 24;
    let (creation, rate, ticks) = match version {
        0 if rest >= 20 => {
            let creation = u32be(f)?;
            let _modified = u32be(f)?;
            let rate = u32be(f)?;
            let ticks = u32be(f)?;
            (
                u64::from(creation),
                rate,
                (ticks != u32::MAX).then_some(u64::from(ticks)),
            )
        }
        1 if rest >= 32 => {
            let creation = u64be(f)?;
            let _modified = u64be(f)?;
            let rate = u32be(f)?;
            let ticks = u64be(f)?;
            (creation, rate, (ticks != u64::MAX).then_some(ticks))
        }
        _ => return Ok((None, None)),
    };
    // QuickTime zaehlt UTC-Sekunden ab 1904. Null steht fuer unbekannt.
    let ms = creation
        .checked_sub(2_082_844_800)
        .and_then(|s| i64::try_from(s).ok())
        .and_then(|s| s.checked_mul(1000));
    Ok((ms, ticks.and_then(|t| dauer(t, rate))))
}

#[derive(Default)]
struct Film {
    header: Daten,
    datum: Option<i64>,
    schluessel: Option<u32>,
    budget: usize,
}

fn schluessel(f: &mut File, ende: u64) -> io::Result<Option<u32>> {
    if ende - f.stream_position()? < 8 {
        return Ok(None);
    }
    let _flags = u32be(f)?;
    let anzahl = u32be(f)?;
    for nummer in 1..=anzahl.min(1024) {
        let start = f.stream_position()?;
        if ende - start < 8 {
            break;
        }
        let len = u64::from(u32be(f)?);
        if len < 8 || len > ende - start {
            break;
        }
        let ns = bytes::<4>(f)?;
        if ns == *b"mdta"
            && len == 8 + 32
            && bytes::<32>(f)? == *b"com.apple.quicktime.creationdate"
        {
            return Ok(Some(nummer));
        }
        f.seek(SeekFrom::Start(start + len))?;
    }
    Ok(None)
}

fn boxen(f: &mut File, ende: u64, tiefe: u8, film: &mut Film) -> io::Result<()> {
    while tiefe < 8 && film.budget > 0 {
        let start = f.stream_position()?;
        if start > ende || ende - start < 8 {
            break;
        }
        film.budget -= 1;
        let len = u32be(f)?;
        let art = bytes::<4>(f)?;
        let len = match len {
            0 => ende - start,
            1 if ende - start >= 16 => u64be(f)?,
            n => u64::from(n),
        };
        let pos = f.stream_position()?;
        if len < pos - start || len > ende - start {
            break;
        }
        let bis = start + len;
        let rest = bis - pos;
        match &art {
            b"moov" | b"udta" | b"ilst" => boxen(f, bis, tiefe + 1, film)?,
            b"meta" if rest >= 4 => {
                f.seek(SeekFrom::Current(4))?;
                boxen(f, bis, tiefe + 1, film)?;
            }
            b"mvhd" if rest >= 20 => film.header = mvhd(f, rest)?,
            b"keys" => film.schluessel = schluessel(f, bis)?,
            _ if (art == *b"\xa9day" || film.schluessel == Some(u32::from_be_bytes(art)))
                && rest <= 512 =>
            {
                let mut d = vec![0; rest as usize];
                f.read_exact(&mut d)?;
                if d.get(4..8) == Some(&b"data"[..]) {
                    film.datum = d
                        .get(16..)
                        .and_then(|s| std::str::from_utf8(s).ok())
                        .and_then(zeit);
                }
            }
            _ => {}
        }
        f.seek(SeekFrom::Start(bis))?;
    }
    Ok(())
}

fn wav(f: &mut File, ende: u64) -> io::Result<Daten> {
    let mut datum = None;
    let mut rate = 0;
    let mut groesse = None;
    for _ in 0..1024 {
        let pos = f.stream_position()?;
        if pos > ende || ende - pos < 8 {
            break;
        }
        let art = bytes::<4>(f)?;
        let len = u64::from(u32::from_le_bytes(bytes(f)?));
        if len > ende - pos - 8 {
            break;
        }
        match &art {
            b"fmt " if len >= 12 => {
                f.seek(SeekFrom::Current(8))?;
                rate = u32::from_le_bytes(bytes(f)?);
            }
            b"data" => groesse = Some(len),
            b"bext" if len >= 338 => {
                f.seek(SeekFrom::Current(320))?;
                let d = bytes::<18>(f)?;
                if let Ok(s) = std::str::from_utf8(&d) {
                    if s.is_char_boundary(10) {
                        datum = zeit(&format!("{}T{}", &s[..10], &s[10..]));
                    }
                }
            }
            _ => {}
        }
        f.seek(SeekFrom::Start(pos + 8 + len + len % 2))?;
    }
    Ok((datum, groesse.and_then(|n| dauer(n, rate))))
}

fn lesen_intern(f: &mut File) -> io::Result<Daten> {
    let ende = f.metadata()?.len();
    let kopf = bytes::<12>(f)?;
    if &kopf[..4] == b"RIFF" && &kopf[8..] == b"WAVE" {
        return wav(f, ende);
    }
    if &kopf[..4] == b"fLaC" && kopf[4] & 127 == 0 {
        f.seek(SeekFrom::Start(18))?;
        let info = u64be(f)?;
        return Ok((None, dauer(info & 0xF_FFFF_FFFF, (info >> 44) as u32)));
    }
    if matches!(&kopf[4..8], b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide") {
        let mut film = Film {
            budget: 4096,
            ..Default::default()
        };
        f.rewind()?;
        boxen(f, ende, 0, &mut film)?;
        return Ok((film.datum.or(film.header.0), film.header.1));
    }
    Ok((None, None))
}

pub(super) fn lesen(f: &mut File) -> Daten {
    // Das Handle kommt vom Messen und steht am Dateiende.
    let (datum, dauer) = f
        .rewind()
        .and_then(|()| lesen_intern(f))
        .unwrap_or_default();
    (
        datum.filter(|t| (0..=super::super::metadata::MAX_STARTED_AT * 1000).contains(t)),
        dauer,
    )
}

/// Traegt die Datei selbst ein Ende, und ist es da? `None`: das Format verraet es nicht.
pub(super) fn vollstaendig(f: &mut File) -> io::Result<Option<bool>> {
    let ende = f.metadata()?.len();
    if ende < 12 {
        return Ok(Some(false));
    }
    f.rewind()?;
    let kopf = bytes::<12>(f)?;
    if &kopf[..4] == b"RIFF" && &kopf[8..] == b"WAVE" {
        return riff_vollstaendig(f, ende);
    }
    if matches!(&kopf[4..8], b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide") {
        return film_vollstaendig(f, ende);
    }
    Ok(None)
}

fn riff_vollstaendig(f: &mut File, ende: u64) -> io::Result<Option<bool>> {
    f.seek(SeekFrom::Start(4))?;
    let gesamt = u32::from_le_bytes(bytes(f)?);
    if gesamt == u32::MAX {
        return Ok(None); // ohne Laenge geschrieben (Datenstrom)
    }
    let mut pos = 12;
    while pos + 8 <= ende {
        f.seek(SeekFrom::Start(pos))?;
        let art = bytes::<4>(f)?;
        let len = u32::from_le_bytes(bytes(f)?);
        if &art == b"data" {
            if len == u32::MAX {
                return Ok(None);
            }
            let da = len > 0 && pos + 8 + u64::from(len) <= ende;
            // Steht hinter dem angegebenen Ende noch etwas, wird vielleicht weitergeschrieben.
            let genau = ende.abs_diff(u64::from(gesamt) + 8) <= 1;
            return Ok(if da && !genau { None } else { Some(da) });
        }
        pos += 8 + u64::from(len) + u64::from(len % 2);
    }
    Ok(Some(false))
}

fn film_vollstaendig(f: &mut File, ende: u64) -> io::Result<Option<bool>> {
    let mut pos = 0;
    let mut index = false;
    for _ in 0..4096 {
        if pos == ende {
            return Ok(Some(index));
        }
        if ende - pos < 8 {
            return Ok(None);
        }
        f.seek(SeekFrom::Start(pos))?;
        let len = u32be(f)?;
        let art = bytes::<4>(f)?;
        let len = match len {
            0 => return Ok(None),
            1 if ende - pos >= 16 => u64be(f)?,
            n => u64::from(n),
        };
        if len < 8 {
            return Ok(None);
        }
        if len > ende - pos {
            return Ok(Some(false));
        }
        index |= &art == b"moov";
        // In Stuecken geschrieben: es kann immer noch eines kommen.
        if &art == b"moof" {
            return Ok(None);
        }
        pos += len;
    }
    Ok(None)
}

#[cfg(test)]
#[test]
fn sommerzeitwechsel() {
    let vor = zeit("2026-03-29T01:55:00+01:00").unwrap();
    let nach = zeit("2026-03-29T03:05:00+02:00").unwrap();
    assert_eq!(nach - vor, 600_000);
    let erste = zeit("2026-10-25T02:30:00+02:00").unwrap();
    let zweite = zeit("2026-10-25T02:30:00+01:00").unwrap();
    assert_eq!(zweite - erste, 3_600_000);
}
