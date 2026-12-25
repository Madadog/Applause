//! **Which drum a name means**: "HH Cls Tip", "Sidestick", "Rack Tom 2".
//!
//! A map from somewhere else (a file, a plugin's own note names, a track called
//! "Kick") brings names and no pieces. This reads them, well enough that a
//! pattern moves to another kit without anybody filling in a table, and says
//! nothing when it does not know.

use super::Piece;

/// The drum a name means, and whether it names a *way of striking* it (a
/// rimshot, a choke) rather than the plain hit.
pub fn guess(name: &str) -> Option<(Piece, bool)> {
    use Piece as P;
    let low = name.to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let run: String = words.concat();
    let word = |w: &[&str]| words.iter().any(|x| w.contains(x));
    let has = |w: &[&str]| w.iter().any(|x| run.contains(x));
    // The number in "Tom 2" or "Crash2".
    let number = words.iter().find_map(|w| {
        let digits = w.trim_start_matches(|c: char| c.is_alphabetic());
        digits.parse::<u32>().ok().filter(|n| *n < 10)
    });
    let high = word(&["hi", "high", "h", "upper"]) || has(&["high"]);
    let low_ = word(&["lo", "low", "l", "lower"]);
    let mid = word(&["mid", "middle", "m", "med", "medium"]) || has(&["mid"]);
    let muted = word(&["mute", "muted", "mt", "closed", "short"]) || has(&["mute"]);

    // Sounds that have a drum's word in them and are not one.
    if word(&["metronome", "scratch", "click", "sticks", "seq", "brush"]) {
        return None;
    }
    let struck = word(&[
        "rim", "rims", "rimshot", "edge", "tip", "shank", "bow", "flam", "flams", "roll", "ruff",
        "ruffs", "swirl", "swirls", "drag", "choke", "choked", "chk", "mute", "muted", "grab",
        "hold", "splash", "soft", "ghost", "only", "rest", "stomp",
    ]) || has(&["rimshot", "halfopen", "semiopen"]);

    if has(&["tamb"]) {
        return Some((P::Tambourine, false));
    }
    if has(&["cowbell"]) {
        return Some((P::Cowbell, false));
    }
    if has(&["vibraslap", "vibslap"]) {
        return Some((P::Vibraslap, false));
    }
    if has(&["bongo"]) {
        let p = if low_ { P::BongoLow } else { P::BongoHigh };
        return Some((p, false));
    }
    if has(&["conga"]) {
        let p = match (muted, low_) {
            (true, _) => P::CongaMute,
            (_, true) => P::CongaLow,
            _ => P::CongaHigh,
        };
        return Some((p, false));
    }
    if has(&["timbale"]) {
        let p = if low_ { P::TimbaleLow } else { P::TimbaleHigh };
        return Some((p, false));
    }
    if has(&["agogo"]) {
        let p = if low_ { P::AgogoLow } else { P::AgogoHigh };
        return Some((p, false));
    }
    if has(&["cabasa"]) {
        return Some((P::Cabasa, false));
    }
    if has(&["maraca"]) {
        return Some((P::Maracas, false));
    }
    if has(&["shaker"]) {
        return Some((P::Shaker, false));
    }
    if has(&["whistle"]) {
        let long = word(&["long", "l", "low"]);
        let p = if long {
            P::WhistleLong
        } else {
            P::WhistleShort
        };
        return Some((p, false));
    }
    if has(&["guiro"]) {
        let long = word(&["long"]);
        let p = if long { P::GuiroLong } else { P::GuiroShort };
        return Some((p, false));
    }
    if has(&["clave"]) {
        return Some((P::Claves, false));
    }
    if has(&["woodblock", "wdblock"]) {
        let p = if low_ {
            P::WoodblockLow
        } else {
            P::WoodblockHigh
        };
        return Some((p, false));
    }
    if has(&["cuica", "cuiga"]) {
        let p = if muted { P::CuicaMute } else { P::CuicaOpen };
        return Some((p, false));
    }
    if has(&["triangle"]) {
        let p = if muted {
            P::TriangleMute
        } else {
            P::TriangleOpen
        };
        return Some((p, false));
    }

    let hat = has(&["hihat", "highhat"]) || word(&["hat", "hats", "hh", "hhat", "chh", "ohh"]);
    if hat {
        let p = if word(&["pedal", "foot", "ped", "stomp", "chick"]) {
            P::HatPedal
        } else if word(&["open", "opn", "op", "loose", "semi", "half", "swish", "ohh"])
            || has(&["open"])
        {
            P::HatOpen
        } else {
            P::HatClosed
        };
        let bell = word(&["bell"]);
        return Some((p, struck || bell));
    }
    if has(&["sidestick", "sidekick", "crossstick", "xstick", "rimclick"])
        || word(&["stick", "xstk"])
    {
        return Some((P::SideStick, false));
    }
    if word(&["clap", "claps", "handclap", "handclaps"]) || has(&["handclap"]) {
        return Some((P::Clap, false));
    }
    if word(&["snare", "snares", "sn", "sd", "snr"]) || has(&["snare"]) {
        let other = number == Some(2) || word(&["electric", "alt"]);
        let p = if other { P::SnareAlt } else { P::Snare };
        return Some((p, struck));
    }
    if word(&["kick", "kicks", "bd", "kik"]) || has(&["bassdrum", "kickdrum"]) {
        let other = number == Some(2) || word(&["alt", "l", "left", "acoustic"]);
        return Some((if other { P::KickAlt } else { P::Kick }, false));
    }
    if word(&["china", "chinese", "chinas"]) {
        return Some((P::China, struck));
    }
    if word(&["ride", "rides", "rd"]) {
        let p = if word(&["bell", "cup"]) {
            P::RideBell
        } else if number == Some(2) {
            P::RideAlt
        } else {
            P::Ride
        };
        return Some((p, struck));
    }
    if word(&["splash"]) {
        let choked = word(&["choke", "choked", "mute", "bow"]);
        return Some((P::Splash, choked));
    }
    if word(&["crash", "crashes", "cymbal", "cym", "cymb"]) {
        let other = number.is_some_and(|n| n > 1) || word(&["r", "right"]);
        let bell = word(&["bell"]);
        return Some((if other { P::CrashAlt } else { P::Crash }, struck || bell));
    }
    if word(&["floor"]) || has(&["floortom"]) {
        let deep = low_ || number == Some(2);
        let p = if deep {
            P::TomFloorLow
        } else {
            P::TomFloorHigh
        };
        return Some((p, struck));
    }
    if word(&["tom", "toms", "rack"]) || has(&["tom1", "tom2", "tom3", "tom4", "racktom"]) {
        let p = match (high, mid, low_, number) {
            (true, true, _, _) => P::TomHighMid,
            (_, true, true, _) => P::TomLowMid,
            (_, true, _, n) if n != Some(1) => P::TomLowMid,
            (_, true, ..) => P::TomHighMid,
            (_, _, true, _) => P::TomLow,
            (.., Some(2)) => P::TomHighMid,
            (.., Some(3)) => P::TomLowMid,
            (.., Some(4)) => P::TomLow,
            (.., Some(5)) => P::TomFloorHigh,
            (.., Some(6)) => P::TomFloorLow,
            _ => P::TomHigh,
        };
        return Some((p, struck));
    }
    // Of nothing in particular: a drum machine's rimshot.
    word(&["rim", "rimshot"]).then_some((P::SideStick, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drum_is_known_by_its_own_name() {
        for &p in Piece::ALL {
            let got = guess(p.name()).map(|(g, _)| g);
            assert_eq!(got, Some(p), "{}", p.name());
        }
    }

    #[test]
    fn names_people_and_plugins_use() {
        for (name, piece, alt) in [
            ("BD", Piece::Kick, false),
            ("Kick L", Piece::KickAlt, false),
            ("HH Closed", Piece::HatClosed, false),
            ("Hi-Hat Closed Tip", Piece::HatClosed, true),
            ("Ohh", Piece::HatOpen, false),
            ("HH Semi-Open", Piece::HatOpen, true),
            ("Hi-Hat Foot Splash", Piece::HatPedal, true),
            ("Snare Rimshot", Piece::Snare, true),
            ("Rimshot", Piece::SideStick, false),
            ("Side Stick", Piece::SideStick, false),
            ("Crash Cymbal 1", Piece::Crash, false),
            ("Crash R", Piece::CrashAlt, false),
            ("Crash 1 Choke", Piece::Crash, true),
            ("Ride Cup", Piece::RideBell, false),
            ("Splash L", Piece::Splash, false),
            ("Floor Tom", Piece::TomFloorHigh, false),
            ("Tom 1", Piece::TomHigh, false),
            ("Rack Tom 2 Rimshot", Piece::TomHighMid, true),
            ("Mute Hi Conga", Piece::CongaMute, false),
        ] {
            assert_eq!(guess(name), Some((piece, alt)), "{name}");
        }
        for name in [
            "Metronome Click",
            "Sticks",
            "Bass",
            "Guitar",
            "",
            "Pad 3",
            "Surdo",
        ] {
            assert_eq!(guess(name), None, "{name}");
        }
    }
}
