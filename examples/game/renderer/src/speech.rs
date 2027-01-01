//! What a mouth does for a line of text. A line is sounds with a time each. Typed chat, a
//! script or a microphone can all make one: no sound is played here.
//!
//! Jaw, lips and tongue each go from one sound that needs them to the next one that does.
//! A `t` needs no lips, so in "too" they are round before it, as they are in a real mouth.
use crate::face::Move::{self, *};
use crate::locomotion::smooth;

/// The sounds of English, as far as they can be seen: `P` is also b and m, `T` is d and n.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    Rest,
    P,
    F,
    Th,
    T,
    L,
    S,
    Sh,
    K,
    R,
    W,
    Y,
    H,
    Aa,
    Ae,
    Eh,
    Ih,
    Iy,
    Ah,
    Ao,
    Ow,
    Uh,
    Uw,
    Er,
}
use Sound::*;

/// What a sound needs of a mouth, where it needs something.
struct Shape {
    seconds: f64,
    jaw: Option<f64>,
    lips: Option<&'static [(Move, f64)]>,
    /// How far the tongue is up, and out.
    tongue: Option<[f64; 2]>,
}

impl Sound {
    pub const ALL: [(Sound, &'static str); 24] = [
        (Rest, "-"),
        (P, "P"),
        (F, "F"),
        (Th, "TH"),
        (T, "T"),
        (L, "L"),
        (S, "S"),
        (Sh, "SH"),
        (K, "K"),
        (R, "R"),
        (W, "W"),
        (Y, "Y"),
        (H, "H"),
        (Aa, "AA"),
        (Ae, "AE"),
        (Eh, "EH"),
        (Ih, "IH"),
        (Iy, "IY"),
        (Ah, "AH"),
        (Ao, "AO"),
        (Ow, "OW"),
        (Uh, "UH"),
        (Uw, "UW"),
        (Er, "ER"),
    ];

    fn shape(self) -> Shape {
        let of = |seconds, jaw, lips, tongue| Shape {
            seconds,
            jaw,
            lips,
            tongue,
        };
        const FLAT: Option<[f64; 2]> = Some([0., 0.]);
        match self {
            Rest => of(0.28, Some(0.), Some(&[]), FLAT),
            P => of(0.095, Some(0.07), None, None),
            F => of(
                0.1,
                Some(0.05),
                Some(&[
                    (lower_lip_suck, 0.75),
                    (upper_lip_raiser_l, 0.22),
                    (upper_lip_raiser_r, 0.22),
                ]),
                None,
            ),
            Th => of(0.09, Some(0.13), None, Some([0.12, 0.65])),
            T => of(0.065, Some(0.09), None, Some([0.3, 0.])),
            L => of(0.075, Some(0.16), None, Some([0.4, 0.05])),
            S => of(
                0.1,
                Some(0.03),
                Some(&[(lip_stretcher, 0.3), (lower_lip_depressor, 0.3)]),
                Some([0.12, 0.]),
            ),
            Sh => of(
                0.11,
                Some(0.05),
                Some(&[(lip_funneler, 0.5), (lip_pucker, 0.35)]),
                Some([0.15, 0.]),
            ),
            K => of(0.075, Some(0.13), None, FLAT),
            R => of(
                0.08,
                Some(0.1),
                Some(&[(lip_funneler, 0.25), (lip_pucker, 0.35)]),
                Some([0.15, 0.]),
            ),
            W => of(0.085, Some(0.06), Some(&[(lip_pucker, 0.95)]), None),
            Y => of(0.06, Some(0.08), Some(&[(lip_stretcher, 0.35)]), None),
            H => of(0.05, None, None, None),
            Aa => of(0.14, Some(0.42), Some(&[]), FLAT),
            Ae => of(
                0.14,
                Some(0.36),
                Some(&[
                    (lip_stretcher, 0.3),
                    (upper_lip_raiser_l, 0.15),
                    (upper_lip_raiser_r, 0.15),
                ]),
                FLAT,
            ),
            Eh => of(0.11, Some(0.27), Some(&[(lip_stretcher, 0.25)]), FLAT),
            Ih => of(0.085, Some(0.17), Some(&[(lip_stretcher, 0.25)]), None),
            Iy => of(
                0.12,
                Some(0.1),
                Some(&[
                    (lip_stretcher, 0.5),
                    (lip_corner_puller_l, 0.15),
                    (lip_corner_puller_r, 0.15),
                    (lower_lip_depressor, 0.15),
                ]),
                None,
            ),
            Ah => of(0.085, Some(0.25), Some(&[]), FLAT),
            Ao => of(
                0.14,
                Some(0.36),
                Some(&[(lip_funneler, 0.35), (lip_pucker, 0.15)]),
                FLAT,
            ),
            Ow => of(
                0.12,
                Some(0.25),
                Some(&[(lip_pucker, 0.55), (lip_funneler, 0.25)]),
                FLAT,
            ),
            Uh => of(
                0.08,
                Some(0.16),
                Some(&[(lip_funneler, 0.25), (lip_pucker, 0.15)]),
                None,
            ),
            Uw => of(
                0.12,
                Some(0.1),
                Some(&[(lip_pucker, 0.85), (lip_funneler, 0.08)]),
                None,
            ),
            Er => of(
                0.12,
                Some(0.14),
                Some(&[(lip_funneler, 0.22), (lip_pucker, 0.25)]),
                Some([0.15, 0.]),
            ),
        }
    }

    fn vowel(self) -> bool {
        self as usize >= Aa as usize
    }
}

/// How long before a sound the mouth starts to go there, at most.
const AHEAD: f64 = 0.17;

/// A mouth at one moment of a line.
#[derive(Default)]
pub struct Mouth {
    pub jaw: f64,
    /// 1 where the lips are shut, however far the jaw is open.
    pub shut: f64,
    pub tongue: [f64; 2],
    pub lips: Vec<(Move, f64)>,
}

/// Sounds, and when each ends, in seconds from the start of the line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    sounds: Vec<(Sound, f64)>,
    /// The middles of the syllables with a stress.
    beats: Vec<f64>,
}

impl Line {
    /// For who knows when each sound is, such as a recording: how long they take, in order.
    pub fn timed(sounds: impl IntoIterator<Item = (Sound, f64)>) -> Self {
        let mut line = Self::default();
        line.push(Rest, 0.06);
        for (sound, seconds) in sounds {
            line.push(sound, seconds);
        }
        line.push(Rest, 0.2);
        line
    }

    /// Read English at the pace of someone who talks. `[K EY L]` in it is sounds by name.
    pub fn read(text: &str) -> Self {
        let mut sounds: Vec<(Sound, f64)> = Vec::new();
        let mut stressed = Vec::new();
        let lower = text.to_lowercase();
        let mut rest = lower.as_str();
        while let Some(c) = rest.chars().next() {
            if let Some((named, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
                sounds.extend(by_name(named).into_iter().map(|s| (s, s.shape().seconds)));
                rest = after;
                continue;
            }
            let end = rest
                .find(|c: char| !(c.is_ascii_alphabetic() || c == '\''))
                .unwrap_or(rest.len());
            if end == 0 {
                // The word before a pause takes its time.
                let pause = match c {
                    '.' | '!' | '?' | ':' | ';' => 0.38,
                    ',' | '-' => 0.2,
                    _ => 0.,
                };
                if let Some(digit) = c.to_digit(10) {
                    sounds.extend(spell(DIGITS[digit as usize]).map(|s| (s, s.shape().seconds)));
                } else if pause > 0. && sounds.last().is_some_and(|&(s, _)| s != Rest) {
                    let last = sounds.iter().rposition(|(s, _)| s.vowel());
                    for (_, seconds) in &mut sounds[last.unwrap_or(0)..] {
                        *seconds *= 1.3;
                    }
                    sounds.push((Rest, pause));
                }
                rest = &rest[c.len_utf8()..];
                continue;
            }
            let word = &rest[..end];
            let weak = WEAK.split(' ').any(|w| w == word);
            let first = sounds.len();
            sounds
                .extend(spell(word).map(|s| (s, s.shape().seconds * if weak { 0.8 } else { 1. })));
            let syllable = sounds[first..].iter().position(|(s, _)| s.vowel());
            if let (false, Some(i)) = (weak, syllable) {
                sounds[first + i].1 *= 1.2;
                stressed.push(first + i);
            }
            rest = &rest[end..];
        }
        while sounds.last().is_some_and(|&(s, _)| s == Rest) {
            sounds.pop();
        }
        let mut line = Self::timed(sounds);
        line.beats = stressed.iter().map(|&i| line.middle(i + 1)).collect();
        line
    }

    fn push(&mut self, sound: Sound, seconds: f64) {
        self.sounds.push((sound, self.seconds() + seconds.max(0.)));
    }

    pub fn seconds(&self) -> f64 {
        self.sounds.last().map_or(0., |&(_, end)| end)
    }

    fn start(&self, i: usize) -> f64 {
        i.checked_sub(1).map_or(0., |before| self.sounds[before].1)
    }

    fn middle(&self, i: usize) -> f64 {
        (self.start(i) + self.sounds[i].1) / 2.
    }

    /// The middle of each sound.
    #[cfg(test)]
    pub fn sounds(&self) -> impl Iterator<Item = (Sound, f64)> + '_ {
        (0..self.sounds.len()).map(|i| (self.sounds[i].0, self.middle(i)))
    }

    /// How much weight is on a syllable now: brows and the head go with that.
    pub fn stress(&self, t: f64) -> f64 {
        let near = |beat: &f64| smooth(1. - (t - beat - 0.03).abs() / 0.19);
        self.beats.iter().map(near).fold(0., f64::max)
    }

    /// What is needed of one part of the mouth by the sound before and by the one after, and
    /// how far it is on its way between the two.
    fn between<T>(&self, t: f64, need: impl Fn(Sound) -> Option<T>) -> Option<(T, T, f64)> {
        let mut from = None;
        for (i, &(sound, end)) in self.sounds.iter().enumerate() {
            let Some(need) = need(sound) else { continue };
            let start = self.start(i);
            // It is there for the middle of the sound.
            let edge = (end - start) * if sound.vowel() { 0.36 } else { 0.27 };
            let Some((before, left)) = from.replace((need, end - edge)) else {
                continue;
            };
            let arrives = start + edge;
            if t < arrives {
                let (after, _) = from?;
                let leaves = f64::max(left, arrives - AHEAD);
                return Some((before, after, smooth((t - leaves) / (arrives - leaves))));
            }
        }
        None
    }

    pub fn mouth(&self, t: f64) -> Mouth {
        let mix = |a: f64, b: f64, k: f64| a + (b - a) * k;
        let mut mouth = Mouth::default();
        if let Some((a, b, k)) = self.between(t, |s| s.shape().jaw) {
            mouth.jaw = mix(a, b, k);
        }
        // Every sound but `P` needs them apart.
        if let Some((a, b, k)) = self.between(t, |s| Some(f64::from(u8::from(s == P)))) {
            mouth.shut = mix(a, b, k);
        }
        if let Some((a, b, k)) = self.between(t, |s| s.shape().tongue) {
            mouth.tongue = [0, 1].map(|i| mix(a[i], b[i], k));
        }
        if let Some((a, b, k)) = self.between(t, |s| s.shape().lips) {
            let part = |of: &[(Move, f64)], much: f64| {
                of.iter().map(|&(m, w)| (m, w * much)).collect::<Vec<_>>()
            };
            mouth.lips = [part(a, 1. - k), part(b, k)].concat();
        }
        mouth
    }
}

/// Words with no stress of their own.
const WEAK: &str = "a an the to of and or in on at is are was my your me you it i we he she for as";

const DIGITS: [&str; 10] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
];

/// Words that are not said as they are written.
const WORDS: &str = "\
a=AH i=AY the=TH AH to=T UW of=AH F one=W AH T two=T UW you=Y UW your=Y AO R you're=Y AO R \
i'm=AY P i'll=AY L i've=AY F we're=W IH R they're=TH EH R don't=T OW T T won't=W OW T T \
are=AA R have=H AE F give=K IH F live=L IH F love=L AH F come=K AH P some=S AH P \
done=T AH T gone=K AO T none=T AH T were=W ER where=W EH R there=TH EH R their=TH EH R \
here=H IH R who=H UW what=W AH T was=W AH S do=T UW go=K OW no=T OW so=S OW \
said=S EH T says=S EH S says=S EH S now=T AA UH how=H AA UH wow=W AA UH cow=K AA UH \
down=T AA UH T town=T AA UH T our=AA UH R hour=AA UH R eye=AY eyes=AY S \
people=P IY P L sorry=S AA R IY hello=H EH L OW okay=OW K EY been=P IH T \
friend=F R EH T T again=AH K EH T any=EH T IY many=P EH T IY very=F EH R IY \
enough=IH T AH F through=TH R UW though=TH OW tough=T AH F laugh=L AE F \
work=W ER K word=W ER T world=W ER L T water=W AA T ER watch=W AA SH want=W AA T T \
door=T AO R floor=F L AO R blood=P L AH T flood=F L AH T good=K UH T put=P UH T \
head=H EH T dead=T EH T ready=R EH T IY bread=P R EH T weapon=W EH P AH T \
weather=W EH TH ER hey=H EY they=TH EY buy=P AY guy=K AY \
bear=P EH R wear=W EH R heart=H AA R T learn=L ER T early=ER L IY \
move=P UW F prove=P R UW F nothing=T AH TH IH K something=S AH P TH IH K \
kael=K EY L lyra=L AY R AH";

/// Letters and what they sound like, the first that fits. `^` is the start of a word and `$`
/// its end, and what follows `(` has to come next, one of these letters.
const LETTERS: &str = "\
^kn=T ^wr=R ^gn=T ^wh=W ^x=S mb$=P ng$=K nk=T K tch=SH dge=SH \
tion=SH AH T sion=SH AH T cious=SH AH S tious=SH AH S ture$=SH ER ough=AO augh=AO ould=UH T \
igh=AY eigh=EY ind=AY T T all=AO L alk=AO K war=W AO R wor=W ER wa=W AA qua=K W AA qu=K W \
air=EH R are$=EH R eer=IH R ear=IH R ere$=IH R ire=AY ER ore=AO R oor=AO R our=AO R oar=AO R \
ar=AA R or=AO R er=ER ir=ER ur=ER \
ch=SH sh=SH th=TH ph=F ck=K gh= ss=S ll=L ff=F tt=T dd=T nn=T mm=P pp=P bb=P rr=R gg=K zz=S cc=K \
ee=IY ea=IY ey$=IY ay=EY ai=EY ei=EY ey=EY ie=IY oo=UW oa=OW oe$=OW oi=OY oy=OY ook=UH K \
ou=AA UH ow$=OW ow=AA UH au=AO aw=AO ew=Y UW ue=UW ui=UW \
^y=Y y$=IY y=IH o$=OW e$= es$=S ed$=T le$=L \
c(eiy=S ge$=SH g(y=SH ci=SH \
b=P c=K d=T f=F g=K h=H j=SH k=K l=L m=P n=T p=P r=R s=S t=T v=F w=W x=K S z=S \
a=AE e=EH i=IH o=AA u=AH";

fn by_name(names: &str) -> Vec<Sound> {
    let each = names.split_whitespace().flat_map(|name| {
        let name = name.to_uppercase();
        // Two sounds in one vowel, as in "I", "say" and "boy".
        let pair = match name.as_str() {
            "AY" => Some([Aa, Ih]),
            "EY" => Some([Eh, Iy]),
            "OY" => Some([Ao, Ih]),
            "AW" => Some([Aa, Uh]),
            _ => None,
        };
        let one = Sound::ALL.iter().find(|(_, n)| *n == name).map(|&(s, _)| s);
        pair.into_iter().flatten().chain(one)
    });
    each.collect()
}

/// A word in small letters, as far as English says words as it writes them.
fn spell(word: &str) -> impl Iterator<Item = Sound> {
    entries(WORDS)
        .find(|(known, _)| *known == word)
        .map_or_else(|| by_letter(word), |(_, sounds)| by_name(sounds))
        .into_iter()
}

/// The `key=SOUND SOUND` of a table.
fn entries(table: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    let mut rest = table;
    std::iter::from_fn(move || {
        let (key, after) = rest.split_once('=')?;
        let end = after
            .find('=')
            .map_or(after.len(), |next| after[..next].rfind(' ').unwrap_or(0));
        rest = &after[end..];
        Some((key.trim(), after[..end].trim()))
    })
}

fn by_letter(word: &str) -> Vec<Sound> {
    let word: String = word.chars().filter(|c| *c != '\'').collect();
    let vowel = |c: u8| b"aeiou".contains(&c);
    let letters = word.as_bytes();
    let mut sounds = Vec::new();
    let mut at = 0;
    while at < letters.len() {
        let rest = &word[at..];
        // The e of "make" is not heard, but one hears the a of the alphabet before it.
        if let [a, b, rest @ ..] = &letters[at..] {
            let open = matches!(
                rest,
                [b'e'] | [b'e', b's' | b'd' | b'r'] | [b'i', b'n', b'g']
            );
            if vowel(*a)
                && !vowel(*b)
                && !b"wxy".contains(b)
                && open
                && (at == 0 || !vowel(letters[at - 1]))
            {
                sounds.extend(by_name(match a {
                    b'a' => "EY",
                    b'e' => "IY",
                    b'i' => "AY",
                    b'o' => "OW",
                    _ => "UW",
                }));
                at += 1;
                continue;
            }
        }
        // "my" and "be" have no other vowel.
        let only = at > 0 && !letters[..at].iter().any(|&c| vowel(c) || c == b'y');
        if only && matches!(rest, "y" | "e" | "ie") {
            sounds.extend(by_name(if rest == "e" { "IY" } else { "AY" }));
            break;
        }
        let fits = |key: &str| {
            let (key, next) = key.split_once('(').unwrap_or((key, ""));
            let (key, first) = key.strip_prefix('^').map_or((key, false), |k| (k, true));
            let (key, last) = key.strip_suffix('$').map_or((key, false), |k| (k, true));
            let after = rest.strip_prefix(key)?;
            let follows = next.is_empty() || after.starts_with(|c| next.contains(c));
            ((!first || at == 0) && (!last || after.is_empty()) && follows).then_some(key.len())
        };
        let found = entries(LETTERS).find_map(|(key, said)| Some((fits(key)?, said)));
        let (length, said) = found.unwrap_or((1, ""));
        sounds.extend(by_name(said));
        at += length;
    }
    sounds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::{Face, Mood};

    fn said(text: &str) -> Vec<Sound> {
        let line = Line::read(text);
        line.sounds()
            .map(|(s, _)| s)
            .filter(|&s| s != Rest)
            .collect()
    }

    #[test]
    fn words_become_the_sounds_one_sees() {
        for (text, sounds) in [
            ("make", vec![P, Eh, Iy, K]),
            ("Hey", vec![H, Eh, Iy]),
            ("over", vec![Ow, F, Er]),
            ("watch my back", vec![W, Aa, Sh, P, Aa, Ih, P, Ae, K]),
            ("the night", vec![Th, Ah, T, Aa, Ih, T]),
            ("don't", vec![T, Ow, T, T]),
            ("should", vec![Sh, Uh, T]),
            ("2", vec![T, Uw]),
            ("[K EY L]!", vec![K, Eh, Iy, L]),
        ] {
            assert_eq!(said(text), sounds, "{text}");
        }
        for nothing in ["", "...", "[", "[]", "¿?", "[XX]"] {
            assert_eq!(said(nothing), [], "{nothing}");
        }
    }

    #[test]
    fn every_entry_of_the_tables_names_sounds() {
        for (key, names) in entries(WORDS).chain(entries(LETTERS)) {
            assert!(
                !key.is_empty() && !key.contains(char::is_whitespace),
                "{key}"
            );
            for name in names.split_whitespace() {
                assert!(
                    !by_name(name).is_empty(),
                    "{key} has an unknown sound {name}"
                );
            }
        }
        for (i, (sound, _)) in Sound::ALL.into_iter().enumerate() {
            assert_eq!(sound as usize, i);
        }
    }

    /// The face as it says something, every 60th of a second, with the middles of its sounds.
    fn spoken(text: &str, mood: Option<Mood>) -> Vec<(f64, [f64; crate::face::MOVES.len()])> {
        let mut face = Face::default();
        let line = Line::read(text);
        let mut frames = Vec::new();
        if let Some(mood) = mood {
            face.feel(mood, 1., 60.);
            (0..90).for_each(|_| face.advance(1. / 60., 1., 0., false));
        }
        let seconds = line.seconds();
        face.say(line);
        for i in 1..(seconds * 60.) as usize {
            face.advance(1. / 60., 1., 0., false);
            frames.push((i as f64 / 60., face.weights));
        }
        frames
    }

    #[test]
    fn lips_meet_on_every_p_b_and_m_and_not_on_a_vowel() {
        let text = "Maybe Bob put my map back, mom.";
        for mood in [None].into_iter().chain(Mood::ALL.map(Some)) {
            let frames = spoken(text, mood);
            for (sound, middle) in Line::read(text).sounds() {
                let near =
                    |f: &&(f64, [f64; crate::face::MOVES.len()])| (f.0 - middle).abs() < 0.009;
                let (_, w) = frames
                    .iter()
                    .find(near)
                    .unwrap_or(&frames[frames.len() - 1]);
                let gap = w[jaw_drop as usize] - w[lips_toward as usize];
                let parted = w[upper_lip_raiser_l as usize] + w[lower_lip_depressor as usize];
                if sound == P {
                    assert!(
                        gap.abs() < 1e-9 && parted < 1e-9,
                        "{mood:?} at {middle}: {gap} {parted}"
                    );
                } else if sound.vowel() {
                    assert!(gap > 0.05, "{mood:?} {sound:?} at {middle}: {gap}");
                }
            }
        }
    }

    #[test]
    fn lips_are_round_before_the_sound_that_needs_it() {
        let line = Line::read("[T UW]");
        let t = line.sounds().find(|s| s.0 == T).unwrap().1;
        let round = line
            .mouth(t)
            .lips
            .into_iter()
            .find(|(m, _)| *m == lip_pucker);
        assert!(round.unwrap().1 > 0.25);
    }

    #[test]
    fn a_mouth_never_jumps_and_ends_at_rest() {
        let frames = spoken("Hey, over here. Watch my back, five big boats!", None);
        let fastest = frames
            .windows(2)
            .flat_map(|f| (0..eyes_closed as usize).map(|i| (f[1].1[i] - f[0].1[i]).abs()));
        // From shut to open lips in two frames.
        assert!(fastest.fold(0., f64::max) < 0.5);
        let (_, last) = frames[frames.len() - 1];
        assert!(last[jaw_drop as usize] < 0.01);
    }

    #[test]
    fn a_timed_line_keeps_its_times() {
        let line = Line::timed([(P, 0.1), (Aa, 0.3), (P, 0.1)]);
        let middles: Vec<_> = line.sounds().map(|(_, t)| (t * 1000.).round()).collect();
        assert_eq!(middles, [30., 110., 310., 510., 660.]);
        assert_eq!(line.mouth(0.31).jaw, 0.42);
        assert_eq!(line.mouth(9.).jaw, 0.);
        assert_eq!(Line::default().mouth(0.).jaw, 0.);
    }
}
