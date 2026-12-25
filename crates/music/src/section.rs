//! Rhythm sections: a drummer, a bass player and somebody on chords who have
//! played this sort of thing together before.
//!
//! A [`Section`] names a groove, a bass preset and a comping preset that belong
//! together, what the last two turn to in the bridge, and some changes to hear
//! it over. [`Section::play`] gives each their part over one plan of bars, so
//! that they fill, stop and change together: the bass runs up where the drums
//! fill, and in a break everybody hits with the kick.

use crate::grooves::arrange::{fill_every, plan};
use crate::grooves::shape::{FILL_EVERY, HUMANISE, SEED, SWING, TIME};
use crate::grooves::{self, Groove, PartKind, SwingUnit};
use crate::harmony::{progression, Backing, Progression};
use crate::param::{Knobs, ParamSpec, Params};
use crate::pattern::Pattern;
use crate::player::Preset;
use crate::theory::Key;
use crate::{bass, comp};
use applause_time::MusicalTime;

/// Three parts that belong together.
pub struct Section {
    /// Stable, `section/name`.
    pub id: &'static str,
    pub name: &'static str,
    /// A path, like a groove's.
    pub genre: &'static str,
    pub(crate) tags: &'static str,
    /// Ids, for [`grooves::find`], [`bass::find`] and [`comp::find`].
    pub groove: &'static str,
    pub bass: &'static str,
    pub comp: &'static str,
    /// What the bass and the chords turn to in the bridge; "" for the same
    /// part at half the pace.
    pub bridge: (&'static str, &'static str),
    /// The id of the changes it is best heard over.
    pub progression: &'static str,
}

/// What somebody turned: for everybody, and for each on their own. A knob set
/// for one player wins over the same knob set for all.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SectionParams {
    #[serde(default)]
    pub all: Params,
    #[serde(default)]
    pub drums: Params,
    #[serde(default)]
    pub bass: Params,
    #[serde(default)]
    pub comp: Params,
}

impl SectionParams {
    /// Whether nobody has turned anything.
    pub fn is_empty(&self) -> bool {
        let everybody = [&self.all, &self.drums, &self.bass, &self.comp];
        everybody.into_iter().all(Params::is_empty)
    }
}

/// What the three of them played.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub drums: Pattern,
    pub bass: Pattern,
    pub comp: Pattern,
}

/// The knobs for everybody at once.
const KNOBS: &[ParamSpec] = &[
    SWING,
    ParamSpec::dial(
        "density",
        "Density",
        (-1.0, 1.0),
        0.0,
        "Left is fewer notes from everybody, right is more.",
    ),
    TIME,
    FILL_EVERY,
    HUMANISE,
    SEED,
];

impl Section {
    /// The broad end of the genre.
    pub fn family(&self) -> &'static str {
        self.genre.split('/').next().unwrap_or(self.genre)
    }

    pub fn tags(&self) -> impl Iterator<Item = &'static str> {
        self.tags.split_whitespace()
    }

    /// Who plays the drums. The library's own tests see to it that every name
    /// in here is somebody's, so the first in the book is never the answer.
    pub fn groove(&self) -> &'static Groove {
        grooves::find(self.groove).unwrap_or(&grooves::library()[0])
    }

    pub fn bass(&self) -> &'static Preset {
        bass::find(self.bass).unwrap_or(&bass::PRESETS[0])
    }

    pub fn comp(&self) -> &'static Preset {
        comp::find(self.comp).unwrap_or(&comp::PRESETS[0])
    }

    /// The changes to hear it over when there are none to follow.
    pub fn progression(&self) -> &'static Progression {
        progression(self.progression).unwrap_or(&crate::harmony::PROGRESSIONS[0])
    }

    /// The knobs for everybody, resting where the groove has them. Each player
    /// has their own besides: [`Groove::knobs`] and [`Preset::knobs`].
    pub fn knobs(&self) -> Vec<ParamSpec> {
        let swing = self.groove().swing.amount;
        KNOBS
            .iter()
            .map(|s| match s.id {
                "swing" => s.with_default(swing),
                _ => *s,
            })
            .collect()
    }

    /// Something to play it over: its own changes, in its own meter.
    pub fn backing(&self, key: Key, bars: u32) -> Backing {
        let meter = self.groove().meter;
        Backing::new(key, meter, bars).with_chords(self.progression().over(key, meter, bars))
    }

    /// All three parts. A backing with no plan gets one: main, with a fill as
    /// often as the knob says.
    pub fn play(&self, backing: &Backing, params: &SectionParams) -> Take {
        let knobs = Knobs::new(&self.knobs(), &params.all);
        let mut backing = backing.clone();
        if backing.plan.is_empty() {
            backing.plan = plan(backing.bars(), fill_every(knobs.count("fill_every")));
        }
        let own = self.groove();
        let fitted = (own.meter != backing.meter)
            .then(|| own.fit(backing.meter))
            .flatten();
        let groove = fitted.as_ref().unwrap_or(own);

        let drums_at = params.all.with_own(&params.drums);
        let mut drums = groove.song(&backing.plan, &drums_at);
        drums = Pattern::new(self.name, backing.meter, backing.len, drums.notes);
        if backing.part_in(PartKind::Break) {
            backing.hits = stops(groove, &backing, &drums_at);
        }

        let swing = knobs.get("swing");
        let sixteenths = groove.swing.unit == SwingUnit::Sixteenth;
        let follow = |p: &Preset| {
            // Everybody swings what the drummer swings, unless their part is
            // written in triplets and has no sixteenths to swing.
            let mut all = params.all.clone();
            if !(sixteenths && p.in_triplets()) {
                all.set("swing", swing);
                all.set("swing_unit", sixteenths as u8 as f32);
            }
            all
        };
        let part = |main: &Preset, bridge: Option<&Preset>, own: &Params| -> Pattern {
            let played = main.play(&backing, &follow(main).with_own(own));
            match bridge.filter(|_| backing.part_in(PartKind::Bridge)) {
                Some(b) => {
                    let other = b.play(&backing, &follow(b).with_own(own));
                    in_the_bridge(played, &other, &backing)
                }
                None => played,
            }
        };
        let mut low = part(self.bass(), bass::find(self.bridge.0), &params.bass);
        // The bass comes in with the main beat; an intro is better for waiting.
        let waits = |at: MusicalTime| part_at(&backing, at) == PartKind::Intro;
        if !backing.plan.iter().all(|p| p.0 == PartKind::Intro) {
            low.notes.retain(|n| !waits(n.at));
        }
        let chords = part(self.comp(), comp::find(self.bridge.1), &params.comp);
        Take {
            drums,
            bass: low,
            comp: chords,
        }
    }
}

impl Backing {
    fn part_in(&self, kind: PartKind) -> bool {
        self.plan.iter().any(|(k, n)| *k == kind && *n > 0)
    }
}

fn part_at(backing: &Backing, at: MusicalTime) -> PartKind {
    let bar = Pattern::bar(backing.meter).0.max(1);
    backing.part((at.0.max(0) / bar) as u32)
}

/// One part's notes, with another's in the bridge.
fn in_the_bridge(main: Pattern, other: &Pattern, backing: &Backing) -> Pattern {
    let bridge = |at: MusicalTime| part_at(backing, at) == PartKind::Bridge;
    let mut notes = main.notes;
    notes.retain(|n| !bridge(n.at));
    notes.extend(other.notes.iter().filter(|n| bridge(n.at)));
    Pattern::new(main.name, main.meter, main.len, notes)
}

/// Where the kick and the crash land in the breaks, on the written grid: the
/// others are swung later, by themselves.
fn stops(groove: &Groove, backing: &Backing, params: &Params) -> Vec<MusicalTime> {
    let dry = params
        .clone()
        .with("swing", groove.swing.written)
        .with("humanise", 0.0)
        .with("pocket", 0.0);
    let mut out: Vec<MusicalTime> = groove
        .song(&backing.plan, &dry)
        .notes
        .iter()
        .filter(|n| part_at(backing, n.at) == PartKind::Break)
        .filter(|n| matches!(n.pitch, 35 | 36 | 49 | 52 | 57) && n.velocity > 0.7)
        .map(|n| n.at)
        .collect();
    out.dedup();
    out
}

/// Every rhythm section.
pub fn sections() -> &'static [Section] {
    SECTIONS
}

/// The section with this id.
pub fn find(id: &str) -> Option<&'static Section> {
    SECTIONS.iter().find(|s| s.id == id)
}

#[allow(clippy::too_many_arguments)]
const fn s(
    id: &'static str,
    name: &'static str,
    genre: &'static str,
    tags: &'static str,
    players: [&'static str; 3],
    bridge: (&'static str, &'static str),
    progression: &'static str,
) -> Section {
    Section {
        id,
        name,
        genre,
        tags,
        groove: players[0],
        bass: players[1],
        comp: players[2],
        bridge,
        progression,
    }
}

#[rustfmt::skip]
const SECTIONS: &[Section] = &[
    // ---- Rock and metal ----
    s("section/rock", "Straight Rock", "Rock/Straight", "backbeat eighths", ["rock/eighths", "bass/rock-eighths", "comp/power-eighths"], ("bass/rock-ballad", "comp/power-open"), "mixolydian"),
    s("section/arena", "Arena", "Rock/Arena", "anthem big", ["rock/four-floor", "bass/rock-pedal", "comp/power-open"], ("bass/pop-roots", "comp/strings"), "pop"),
    s("section/hard-rock", "Hard Rock", "Rock/Hard", "riff heavy", ["rock/hard", "bass/hard-rock", "comp/power-open"], ("bass/rock-riff", "comp/power-eighths"), "mixolydian"),
    s("section/grunge", "Quiet, then Loud", "Rock/Alternative", "grunge nineties", ["rock/grunge", "bass/grunge", "comp/power-open"], ("bass/half-time", "comp/post-punk"), "minor-pop"),
    s("section/indie", "Indie Dance", "Rock/Indie", "dance-punk octaves", ["rock/indie", "bass/indie-octaves", "comp/indie-strum"], ("bass/post-punk", "comp/post-punk"), "pop"),
    s("section/post-punk", "Post-punk", "Rock/Post-punk", "dark toms chorus", ["rock/tribal", "bass/post-punk", "comp/post-punk"], ("bass/rock-eighths", "comp/warm-pad"), "minor-pop"),
    s("section/motorik", "Motorik", "Rock/Krautrock", "hypnotic driving", ["rock/motorik", "bass/motorik", "comp/rock-organ"], ("bass/rock-ballad", "comp/ambient"), "minor-vamp"),
    s("section/surf", "Surf", "Rock/Surf", "sixties reverb", ["rock/surf", "bass/surf", "comp/surf"], ("bass/garage", "comp/garage"), "andalusian"),
    s("section/garage", "Garage", "Rock/Garage", "sixties stomp", ["rock/garage", "bass/garage", "comp/garage"], ("bass/rock-pedal", "comp/organ"), "three-chord"),
    s("section/punk", "Punk", "Rock/Punk", "fast loud", ["rock/punk", "bass/punk", "comp/punk"], ("bass/half-time", "comp/power-open"), "punk"),
    s("section/half-time", "Half-time Heavy", "Rock/Half-time", "wide slow", ["rock/half-time", "bass/half-time", "comp/power-open"], ("bass/rock-eighths", "comp/power-eighths"), "epic"),
    s("section/rock-shuffle", "Rock Shuffle", "Rock/Shuffle", "triplets boogie", ["rock/shuffle", "bass/blues-shuffle", "comp/blues-shuffle"], ("bass/blues-box", "comp/blues-piano"), "blues"),
    s("section/prog-seven", "Seven-eight", "Rock/Progressive", "odd 7/8", ["rock/seven", "bass/prog", "comp/rock-organ"], ("bass/rock-pedal", "comp/strings"), "minor-pop"),
    s("section/rock-ballad", "Six-eight Anthem", "Rock/Ballad", "6/8 slow", ["rock/six-eight", "bass/soul-ballad", "comp/six-eight-pick"], ("bass/rock-ballad", "comp/power-open"), "pop"),
    s("section/metal-gallop", "Gallop", "Metal/Heavy", "riding fast", ["metal/gallop", "bass/gallop", "comp/gallop"], ("bass/rock-pedal", "comp/power-open"), "epic"),
    s("section/thrash", "Thrash", "Metal/Thrash", "fast tight", ["metal/thrash", "bass/thrash", "comp/thrash"], ("bass/breakdown", "comp/breakdown"), "minor-vamp"),
    s("section/breakdown", "Breakdown", "Metal/Core", "half-time syncopated", ["metal/breakdown", "bass/breakdown", "comp/breakdown"], ("bass/half-time", "comp/power-open"), "doom"),
    s("section/doom", "Doom", "Metal/Doom", "slow fuzz", ["metal/doom", "bass/doom", "comp/doom"], ("bass/grunge", "comp/rock-organ"), "doom"),
    // ---- Pop ----
    s("section/pop", "Dance Pop", "Pop/Dance", "radio four-on-the-floor", ["pop/four", "bass/pop-eighths", "comp/piano-pop"], ("bass/pop-roots", "comp/warm-pad"), "pop"),
    s("section/bedroom-pop", "Bedroom Pop", "Pop/Modern", "sparse soft", ["pop/modern", "bass/pop-roots", "comp/neo-soul"], ("bass/pop-syncopated", "comp/piano-ballad"), "fifties"),
    s("section/sixties", "Beat Group", "Pop/Sixties", "mersey jangle", ["pop/sixties", "bass/pop-sixties", "comp/indie-strum"], ("bass/two-beat", "comp/campfire"), "fifties"),
    s("section/synth-pop", "Synth Pop", "Pop/Synth", "eighties machines", ["pop/synth", "bass/pop-syncopated", "comp/synth-stabs"], ("bass/synthwave-octaves", "comp/synth-arp"), "minor-pop"),
    // ---- Soul, funk, disco, R&B, gospel ----
    s("section/motown", "Detroit", "Soul/Motown", "sixties tambourine", ["soul/motown", "bass/motown", "comp/motown-piano"], ("bass/pop-sixties", "comp/organ"), "soul"),
    s("section/memphis", "Memphis", "Soul/Southern", "horns pocket", ["soul/memphis", "bass/memphis", "comp/soul-keys"], ("bass/rock-ballad", "comp/organ"), "folk"),
    s("section/boogaloo", "Boogaloo", "Soul/Boogaloo", "latin-soul claps", ["soul/boogaloo", "bass/boogaloo", "comp/montuno"], ("bass/memphis", "comp/soul-keys"), "dorian-vamp"),
    s("section/soul-ballad", "Soul Ballad", "Soul/Ballad", "6/8 church slow", ["soul/six-eight", "bass/soul-ballad", "comp/organ"], ("bass/doo-wop", "comp/doo-wop"), "fifties"),
    s("section/funk", "On the One", "Funk/Classic", "one scratch", ["funk/on-the-one", "bass/funk-one", "comp/funk-scratch"], ("bass/slap", "comp/clav"), "one-chord-minor"),
    s("section/funk-sixteenths", "Sixteenth Funk", "Funk/Classic", "busy ghosts", ["funk/ghosts", "bass/funk-sixteenths", "comp/clav"], ("bass/funk-one", "comp/funk-scratch"), "dorian-vamp"),
    s("section/slap", "Slap Funk", "Funk/Linear", "slap linear", ["funk/linear", "bass/slap", "comp/funk-scratch"], ("bass/linear", "comp/soul-keys"), "minor-vamp"),
    s("section/go-go", "Go-go", "Funk/Go-go", "swung congas", ["funk/go-go", "bass/go-go", "comp/go-go"], ("bass/greasy", "comp/organ"), "minor-vamp"),
    s("section/disco", "Disco", "Disco/Classic", "strings octaves", ["disco/classic", "bass/disco", "comp/disco-guitar"], ("bass/disco-gallop", "comp/disco-strings"), "minor-pop"),
    s("section/nu-disco", "Nu-disco", "Disco/Nu", "french filter", ["disco/nu", "bass/nu-disco", "comp/filter-chords"], ("bass/disco", "comp/disco-guitar"), "house"),
    s("section/neo-soul", "Neo-soul", "R&B/Neo-soul", "laid-back late", ["rnb/neo-soul", "bass/neo-soul", "comp/neo-soul"], ("bass/slow-jam", "comp/slow-jam"), "soul"),
    s("section/new-jack", "New Jack", "R&B/New Jack", "nineties swing", ["rnb/new-jack", "bass/new-jack", "comp/new-jack"], ("bass/slow-jam", "comp/neo-soul"), "minor-pop"),
    s("section/slow-jam", "Slow Jam", "R&B/Slow Jam", "late intimate", ["rnb/slow-jam", "bass/slow-jam", "comp/slow-jam"], ("bass/pop-roots", "comp/warm-pad"), "soul"),
    s("section/gospel-shout", "Shout", "Gospel/Shout", "fast praise", ["gospel/shout", "bass/gospel-shout", "comp/gospel-shout"], ("bass/boogie", "comp/organ"), "gospel"),
    s("section/gospel", "Sunday", "Gospel/Contemporary", "chops pocket", ["gospel/pocket", "bass/gospel-pocket", "comp/gospel"], ("bass/rock-ballad", "comp/organ"), "gospel"),
    // ---- Hip hop ----
    s("section/boom-bap", "Boom Bap", "Hip Hop/Boom Bap", "dusty sampled", ["hiphop/boom-bap", "bass/boom-bap", "comp/boom-bap"], ("bass/lo-fi", "comp/lo-fi"), "minor-vamp"),
    s("section/lo-fi", "Lo-fi", "Hip Hop/Lo-fi", "study soft", ["hiphop/lo-fi", "bass/lo-fi", "comp/lo-fi"], ("bass/pop-roots", "comp/neo-soul"), "two-five"),
    s("section/west-coast", "West Coast", "Hip Hop/West Coast", "g-funk lazy", ["hiphop/west-coast", "bass/west-coast", "comp/west-coast"], ("bass/pop-roots", "comp/slow-jam"), "minor-vamp"),
    s("section/trap", "Trap", "Hip Hop/Trap", "808 hats", ["hiphop/trap", "bass/eight-oh-eight", "comp/trap-keys"], ("bass/pop-roots", "comp/warm-pad"), "minor-pop"),
    s("section/drill", "Drill", "Hip Hop/Drill", "sliding dark", ["hiphop/drill", "bass/drill", "comp/trap-keys"], ("bass/eight-oh-eight", "comp/piano-ballad"), "andalusian"),
    s("section/phonk", "Phonk", "Hip Hop/Phonk", "cowbell drift", ["hiphop/phonk", "bass/phonk", "comp/trap-keys"], ("bass/crunk", "comp/warm-pad"), "minor-vamp"),
    // ---- Jazz and blues ----
    s("section/swing", "Swing Trio", "Jazz/Swing", "standards walking", ["jazz/medium-swing", "bass/walking", "comp/jazz"], ("bass/two-feel", "comp/freddie"), "turnaround"),
    s("section/bebop", "Bebop", "Jazz/Bebop", "fast up-tempo", ["jazz/up-tempo", "bass/walking-chromatic", "comp/jazz-busy"], ("bass/two-feel", "comp/jazz"), "turnaround"),
    s("section/jazz-ballad", "Jazz Ballad", "Jazz/Ballad", "brushes slow", ["jazz/ballad-brushes", "bass/jazz-ballad", "comp/jazz-ballad"], ("bass/two-feel", "comp/jazz"), "two-five"),
    s("section/jazz-waltz", "Jazz Waltz", "Jazz/Waltz", "3/4", ["jazz/waltz", "bass/jazz-waltz", "comp/jazz-waltz"], ("bass/jazz-ballad", "comp/jazz-ballad"), "two-five"),
    s("section/big-band", "Big Band", "Jazz/Big Band", "four-to-the-bar dance", ["jazz/big-band", "bass/walking-inside", "comp/freddie"], ("bass/two-feel", "comp/charleston"), "blues"),
    s("section/second-line", "Second Line", "Jazz/New Orleans", "street parade", ["jazz/second-line", "bass/second-line", "comp/blues-piano"], ("bass/march", "comp/polka"), "three-chord"),
    s("section/fusion", "Fusion", "Jazz/Fusion", "sixteenths modern", ["jazz/fusion", "bass/fusion", "comp/clav"], ("bass/funk-one", "comp/neo-soul"), "dorian-vamp"),
    s("section/stride", "Stride Trio", "Jazz/Stride", "piano ragtime", ["jazz/big-band", "bass/stride", "comp/stride-right"], ("bass/stride-double", "comp/charleston"), "turnaround"),
    s("section/chicago-blues", "Chicago Blues", "Blues/Shuffle", "shuffle bar-band", ["blues/chicago", "bass/blues-walk", "comp/blues-piano"], ("bass/blues-box", "comp/organ"), "blues"),
    s("section/texas-blues", "Texas Shuffle", "Blues/Shuffle", "driving guitar", ["blues/texas", "bass/blues-shuffle", "comp/blues-shuffle"], ("bass/blues-walk", "comp/freddie"), "blues"),
    s("section/slow-blues", "Slow Blues", "Blues/Slow", "12/8", ["blues/slow-twelve", "bass/slow-blues", "comp/slow-blues"], ("bass/soul-ballad", "comp/organ"), "blues"),
    s("section/boogie", "Boogie-woogie", "Blues/Boogie", "eight-to-the-bar piano", ["rock/shuffle", "bass/boogie", "comp/boogie"], ("bass/boogie-octaves", "comp/blues-piano"), "blues"),
    // ---- Country and folk ----
    s("section/two-step", "Two-step", "Country/Two-step", "honky-tonk dancehall", ["country/two-step", "bass/two-beat", "comp/country-two-step"], ("bass/western-swing", "comp/freddie"), "three-chord"),
    s("section/train", "Train", "Country/Train", "boom-chicka brushes", ["country/train", "bass/travelling", "comp/country-strum"], ("bass/country-walkup", "comp/campfire"), "folk"),
    s("section/country-waltz", "Country Waltz", "Country/Waltz", "3/4 slow-dance", ["country/waltz", "bass/country-waltz", "comp/country-waltz"], ("bass/ballad", "comp/strings"), "three-chord"),
    s("section/modern-country", "Modern Country", "Country/Modern", "radio arena", ["country/modern", "bass/country-loose", "comp/sixteenth-strum"], ("bass/rock-ballad", "comp/power-open"), "pop"),
    s("section/honky-tonk", "Honky-tonk", "Country/Honky-tonk", "shuffle walking", ["country/shuffle", "bass/country-fours", "comp/freddie"], ("bass/western-swing", "comp/blues-piano"), "three-chord"),
    s("section/rockabilly", "Rockabilly", "Country/Rockabilly", "slap fifties", ["country/rockabilly", "bass/rockabilly", "comp/rockabilly"], ("bass/walking-inside", "comp/rock-n-roll"), "blues"),
    s("section/jig", "Jig", "Folk/Celtic", "6/8 session", ["folk/jig", "bass/celtic", "comp/jig"], ("bass/ballad", "comp/six-eight-pick"), "mixolydian"),
    s("section/folk-stomp", "Stomp and Strum", "Folk/Stomp", "claps anthem", ["folk/stomp", "bass/stomp", "comp/folk-strum"], ("bass/ballad", "comp/travis"), "folk"),
    s("section/polka", "Polka", "Folk/Polka", "oom-pah 2/4", ["folk/polka", "bass/polka", "comp/polka"], ("bass/walking-inside", "comp/merengue"), "three-chord"),
    // ---- Jamaica ----
    s("section/one-drop", "One Drop", "Reggae/Roots", "roots bubble", ["reggae/one-drop", "bass/one-drop", "comp/bubble"], ("bass/rockers", "comp/skank-double"), "minor-vamp"),
    s("section/rockers", "Rockers", "Reggae/Rockers", "driving chop", ["reggae/rockers", "bass/rockers", "comp/skank-double"], ("bass/one-drop", "comp/bubble"), "minor-pop"),
    s("section/dub", "Dub", "Reggae/Dub", "echo steppers space", ["reggae/steppers", "bass/dub", "comp/dub-stabs"], ("bass/steppers", "comp/skank"), "minor-vamp"),
    s("section/ska", "Ska", "Reggae/Ska", "upbeat fast", ["reggae/ska", "bass/ska", "comp/ska"], ("bass/punk", "comp/punk"), "fifties"),
    s("section/dancehall", "Dancehall", "Reggae/Dancehall", "digital riddim", ["reggae/dancehall", "bass/dancehall", "comp/dancehall"], ("bass/reggaeton", "comp/skank"), "minor-vamp"),
    // ---- Latin, Brazil, Africa ----
    s("section/salsa", "Salsa", "Latin/Salsa", "clave mambo 2-3", ["latin/mambo", "bass/tumbao", "comp/montuno"], ("bass/son", "comp/cha-cha"), "salsa"),
    s("section/son", "Son", "Latin/Son", "clave acoustic 3-2", ["latin/son", "bass/son", "comp/montuno-three-two"], ("bass/tumbao", "comp/montuno"), "salsa"),
    s("section/cha-cha", "Cha-cha-cha", "Latin/Cha-cha", "dance guiro", ["latin/cha-cha", "bass/cha-cha", "comp/cha-cha"], ("bass/tumbao", "comp/montuno"), "dorian-vamp"),
    s("section/merengue", "Merengue", "Latin/Merengue", "fast accordion", ["latin/merengue", "bass/merengue", "comp/merengue"], ("bass/cumbia", "comp/montuno"), "three-chord"),
    s("section/cumbia", "Cumbia", "Latin/Cumbia", "accordion guiro", ["latin/cumbia", "bass/cumbia", "comp/cumbia"], ("bass/son", "comp/reggaeton"), "minor-vamp"),
    s("section/bachata", "Bachata", "Latin/Bachata", "romantic guitar", ["latin/bachata", "bass/bachata", "comp/bachata"], ("bass/bolero", "comp/bolero"), "andalusian"),
    s("section/bolero", "Bolero", "Latin/Bolero", "slow romantic", ["latin/bolero", "bass/bolero", "comp/bolero"], ("bass/son", "comp/piano-ballad"), "minor-two-five"),
    s("section/tango", "Tango", "Latin/Tango", "dramatic marcato", ["latin/tango", "bass/tango", "comp/tango"], ("bass/habanera", "comp/reggaeton"), "minor-two-five"),
    s("section/reggaeton", "Reggaeton", "Latin/Reggaeton", "dembow perreo", ["latin/reggaeton", "bass/reggaeton", "comp/reggaeton"], ("bass/pop-roots", "comp/piano-ballad"), "minor-pop"),
    s("section/bossa", "Bossa Nova", "Brazilian/Bossa Nova", "soft guitar", ["brazil/bossa", "bass/bossa", "comp/bossa-guitar"], ("bass/jazz-ballad", "comp/bossa-piano"), "bossa"),
    s("section/samba", "Samba", "Brazilian/Samba", "carnival cavaquinho", ["brazil/samba", "bass/samba", "comp/samba-cavaquinho"], ("bass/partido-alto", "comp/bossa-piano"), "turnaround"),
    s("section/baiao", "Baiao", "Brazilian/Baiao", "forro accordion", ["brazil/baiao", "bass/baiao", "comp/baiao"], ("bass/two-beat", "comp/polka"), "mixolydian"),
    s("section/afrobeat", "Afrobeat", "Afro/Afrobeat", "lagos hypnotic horns", ["afro/afrobeat", "bass/afrobeat", "comp/afrobeat"], ("bass/funk-one", "comp/afrobeat-horns"), "one-chord-minor"),
    s("section/highlife", "Highlife", "Afro/Highlife", "ghana sunny", ["afro/highlife", "bass/highlife", "comp/highlife"], ("bass/soukous", "comp/soukous"), "three-chord"),
    s("section/soukous", "Soukous", "Afro/Soukous", "congo sebene", ["afro/soukous", "bass/soukous", "comp/soukous"], ("bass/highlife", "comp/highlife"), "three-chord"),
    s("section/amapiano", "Amapiano", "Afro/Amapiano", "log-drum shaker", ["afro/amapiano", "bass/log-drum", "comp/amapiano"], ("bass/pop-roots", "comp/warm-pad"), "house"),
    // ---- House, techno and their children ----
    s("section/house", "Chicago House", "House/Classic", "piano organ", ["house/classic", "bass/house", "comp/house-piano"], ("bass/deep-house", "comp/house-organ"), "house"),
    s("section/deep-house", "Deep House", "House/Deep", "warm ninths", ["house/deep", "bass/deep-house", "comp/deep-chords"], ("bass/dub-techno", "comp/warm-pad"), "house"),
    s("section/tech-house", "Tech House", "House/Tech", "rolling club", ["house/tech", "bass/tech-house", "comp/techno-stab"], ("bass/jackin", "comp/house-organ"), "one-chord-minor"),
    s("section/festival", "Festival", "House/Progressive", "big-room", ["house/progressive", "bass/house", "comp/big-chords"], ("bass/pop-roots", "comp/trance-gate"), "minor-pop"),
    s("section/techno", "Techno", "Techno/Peak Time", "warehouse rumble", ["techno/driving", "bass/techno-rumble", "comp/techno-stab"], ("bass/techno-sixteenths", "comp/dub-techno"), "one-chord-minor"),
    s("section/acid", "Acid", "Techno/Acid", "303 squelch", ["techno/acid", "bass/acid", "comp/techno-stab"], ("bass/house", "comp/rave"), "one-chord-minor"),
    s("section/dub-techno", "Dub Techno", "Techno/Dub", "deep echo", ["techno/dub", "bass/dub-techno", "comp/dub-techno"], ("bass/minimal", "comp/ambient"), "minor-vamp"),
    s("section/trance", "Trance", "Electronic/Trance", "uplifting gate", ["electronic/trance", "bass/trance", "comp/trance-gate"], ("bass/pop-roots", "comp/trance-arp"), "minor-pop"),
    s("section/synthwave", "Synthwave", "Electronic/Synthwave", "eighties night", ["electronic/synthwave", "bass/synthwave", "comp/synth-arp"], ("bass/synthwave-arp", "comp/synth-stabs"), "minor-pop"),
    s("section/electro", "Electro", "Electronic/Electro", "808 robots", ["electronic/electro", "bass/electro", "comp/synth-stabs"], ("bass/ebm", "comp/random-arp"), "minor-vamp"),
    s("section/uk-garage", "UK Garage", "Electronic/UK Garage", "2-step skippy", ["electronic/uk-garage", "bass/uk-garage", "comp/garage-organ"], ("bass/house", "comp/house-organ"), "house"),
    s("section/dubstep", "Dubstep", "Electronic/Dubstep", "half-time sub", ["electronic/dubstep", "bass/dubstep", "comp/dubstep-stab"], ("bass/house", "comp/skank"), "minor-vamp"),
    s("section/trip-hop", "Trip Hop", "Electronic/Trip Hop", "dark slow", ["electronic/trip-hop", "bass/trip-hop", "comp/lo-fi"], ("bass/dub", "comp/strings"), "minor-vamp"),
    s("section/downtempo", "Downtempo", "Electronic/Downtempo", "chillout", ["electronic/downtempo", "bass/lo-fi", "comp/warm-pad"], ("bass/one-drop", "comp/euclid-arp"), "two-five"),
    s("section/ambient", "Ambient", "Electronic/Ambient", "still slow", ["electronic/ambient", "bass/ambient", "comp/ambient"], ("bass/dub-techno", "comp/random-arp"), "epic"),
    s("section/idm", "Broken Machines", "Electronic/IDM", "generative polymeter", ["electronic/idm", "bass/euclid-drift", "comp/random-arp"], ("bass/ambient", "comp/euclid-arp"), "minor-pop"),
    s("section/drum-and-bass", "Roller", "Drum & Bass/Roller", "174 rolling", ["dnb/two-step", "bass/dnb-roller", "comp/dnb-pad"], ("bass/reese", "comp/warm-pad"), "minor-pop"),
    s("section/jungle", "Jungle", "Drum & Bass/Jungle", "ragga breaks", ["dnb/jungle", "bass/jungle", "comp/dub-stabs"], ("bass/reese", "comp/skank"), "minor-vamp"),
    s("section/liquid", "Liquid", "Drum & Bass/Liquid", "soulful smooth", ["dnb/liquid", "bass/liquid", "comp/dnb-pad"], ("bass/dnb-roller", "comp/piano-ballad"), "two-five"),
    // ---- The rest of the world, and occasions ----
    s("section/maqsum", "Cairo", "Middle Eastern/Maqsum", "darbuka oud", ["mideast/maqsum", "bass/maqsum", "comp/oud"], ("bass/raga-drone", "comp/strings"), "andalusian"),
    s("section/bhangra", "Bhangra", "Indian/Bhangra", "dhol party", ["india/bhangra", "bass/bhangra", "comp/harmonium"], ("bass/raga-drone", "comp/house-piano"), "minor-vamp"),
    s("section/flamenco", "Rumba Flamenca", "Flamenco/Rumba", "palmas nylon", ["flamenco/rumba", "bass/flamenco", "comp/flamenco"], ("bass/habanera", "comp/bolero"), "andalusian"),
    s("section/wedding", "Wedding Band", "Balkan/Klezmer", "freylekhs accordion", ["klezmer/bulgar", "bass/balkan", "comp/klezmer"], ("bass/habanera", "comp/tango"), "minor-two-five"),
    s("section/march", "Parade", "Orchestral/March", "brass street", ["march/street", "bass/march", "comp/march"], ("bass/waltz", "comp/strings"), "three-chord"),
    s("section/waltz", "Ballroom Waltz", "Orchestral/Waltz", "3/4 viennese", ["orchestral/viennese", "bass/waltz", "comp/waltz"], ("bass/jazz-ballad", "comp/strings"), "three-chord"),
    s("section/trailer", "Trailer", "Orchestral/Cinematic", "epic ostinato taiko", ["orchestral/taiko", "bass/cinematic", "comp/staccato"], ("bass/ambient", "comp/cinematic-pulse"), "epic"),
    s("section/power-ballad", "Power Ballad", "Ballad/Rock", "eighties big slow", ["ballad/power", "bass/rock-ballad", "comp/power-ballad"], ("bass/rock-eighths", "comp/power-open"), "pop"),
    s("section/doo-wop", "Doo-wop", "Ballad/Fifties", "12/8 slow-dance", ["ballad/twelve-eight", "bass/doo-wop", "comp/doo-wop"], ("bass/soul-ballad", "comp/organ"), "fifties"),
    s("section/piano-ballad", "Piano Ballad", "Ballad/Pop", "soft slow", ["ballad/piano", "bass/ballad", "comp/piano-ballad"], ("bass/rock-ballad", "comp/piano-quarters"), "pop"),
    s("section/christmas", "Sleigh Bells", "Holiday/Pop", "christmas bright", ["holiday/sleigh", "bass/pop-sixties", "comp/sleigh"], ("bass/two-beat", "comp/strings"), "fifties"),
    s("section/christmas-swing", "Christmas Swing", "Holiday/Swing", "christmas big-band", ["holiday/swing", "bass/walking-inside", "comp/charleston"], ("bass/two-feel", "comp/freddie"), "turnaround"),
];
