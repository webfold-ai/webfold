//! The language signal for the search planner: which language a question is written in.
//!
//! What it is: a dependency-free detector for the languages [`Lang`] names. It reads the
//! Unicode script of the text first — Han, Kana, Hangul, Cyrillic, Arabic, Devanagari, Greek,
//! Hebrew, Thai — and, inside the Latin script, it scores closed-class stopwords and keeps the
//! language that leads the others by a margin. A caller may pass an explicit hint, and the hint
//! always wins. The module also holds the interrogative and imperative frame words the
//! classifier uses to recognise a question, one list per language.
//!
//! What it guarantees: [`detect`] is total — every input, including the empty string, text in
//! any script, and text with no letters at all, returns a language and never panics; a hint
//! wins over detection; a text whose dominant script is not Latin is decided by that script
//! alone; a Latin text is decided only when exactly one language leads, and is otherwise
//! [`Lang::Und`]; the detector never slices on a non-char boundary.
//!
//! What it deliberately does not do: it does not claim accuracy. There is no model file, no
//! corpus and no training data here, only the constants in this file, so the detector covers the
//! languages of [`Lang`] and separates the Latin ones by a handful of closed-class words.
//! Portuguese and Spanish share most of their function words and are told apart by the margin
//! rule rather than reliably; a caller that needs certainty passes a hint. It does not detect a
//! language inside a mixed text (the dominant script wins), and it does not translate, stem or
//! judge the quality of a question. A trained detector replaces this one through the
//! [`LangDetector`] trait without a change to the planner.

use crate::search::plan::types::Lang;

/// The number of distinct closed-class words a Latin text must hold for the leading language
/// to be believed. Below this the answer is [`Lang::Und`].
const MIN_HITS: usize = 1;

/// The number of hits the leading language must hold over the runner-up. A tie is a tie, and a
/// tie is [`Lang::Und`]: guessing between two languages is worse than admitting the doubt.
const MIN_MARGIN: usize = 1;

/// The score a Turkish-specific letter adds to the Turkish score. `ı`, `İ`, `ğ`, `Ğ`, `ş` and
/// `Ş` appear in no other language this module scores, so one of them is a strong hint.
const TURKISH_MARKER_BONUS: usize = 2;

/// A detector of the language of a text.
///
/// The planner uses [`detect`], the in-repo heuristic. A trained detector (a trigram model, a
/// service) can be dropped in behind this trait without a change to the planner: the plan stores
/// the language, never the detector that produced it.
pub trait LangDetector: Send + Sync {
    /// The language of `text`, and where the answer came from.
    fn detect(&self, text: &str) -> (Lang, &'static str);
}

/// The in-repo detector: script first, then a stopword margin.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeuristicDetector;

impl LangDetector for HeuristicDetector {
    fn detect(&self, text: &str) -> (Lang, &'static str) {
        detect_heuristic(text)
    }
}

/// Detects the language of `text`.
///
/// An explicit `hint` wins: the answer is `(hint, "hint")` and the text is not read at all.
/// Without a hint the in-repo heuristic decides, and the second element of the pair names the
/// signal that decided it (`"script:kana"`, `"stopword-margin"`, `"no-letters"`, …).
#[must_use]
pub fn detect(text: &str, hint: Option<Lang>) -> (Lang, &'static str) {
    if let Some(lang) = hint {
        return (lang, "hint");
    }
    detect_heuristic(text)
}

/// Detects the language of `text` with a detector of the caller's choosing.
///
/// The hint still wins: a caller that states the language is not asking the detector.
#[must_use]
pub fn detect_with(
    detector: &dyn LangDetector,
    text: &str,
    hint: Option<Lang>,
) -> (Lang, &'static str) {
    if let Some(lang) = hint {
        return (lang, "hint");
    }
    detector.detect(text)
}

/// The closed-class words that mark a language, one list per language.
///
/// The lists are short on purpose: a word that several languages share is worth little as
/// evidence, and a long list of common nouns is worth nothing at all. The lists for the
/// non-Latin languages are there for completeness — those languages are decided by their script,
/// and their stopwords are never consulted.
#[must_use]
pub fn stopwords(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::En => EN_STOPWORDS,
        Lang::Es => ES_STOPWORDS,
        Lang::Fr => FR_STOPWORDS,
        Lang::De => DE_STOPWORDS,
        Lang::Pt => PT_STOPWORDS,
        Lang::It => IT_STOPWORDS,
        Lang::Id => ID_STOPWORDS,
        Lang::Tr => TR_STOPWORDS,
        Lang::Ru => RU_STOPWORDS,
        Lang::Ja => JA_STOPWORDS,
        Lang::Zh => ZH_STOPWORDS,
        Lang::Ko => KO_STOPWORDS,
        Lang::Ar => AR_STOPWORDS,
        Lang::Hi => HI_STOPWORDS,
        Lang::El => EL_STOPWORDS,
        Lang::He => HE_STOPWORDS,
        Lang::Th => TH_STOPWORDS,
        Lang::Und => &[],
    }
}

/// The interrogative and imperative words that open a question, one list per language.
///
/// A question opens with one of these; a term list does not. The list is used only for the
/// *first* word of the text, and a language that does not separate its words with spaces
/// (Japanese, Chinese, Thai) matches on the head of the text instead of on a whole word.
#[must_use]
pub fn frame_words(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::En => EN_FRAME,
        Lang::Es => ES_FRAME,
        Lang::Fr => FR_FRAME,
        Lang::De => DE_FRAME,
        Lang::Pt => PT_FRAME,
        Lang::It => IT_FRAME,
        Lang::Id => ID_FRAME,
        Lang::Tr => TR_FRAME,
        Lang::Ru => RU_FRAME,
        Lang::Ja => JA_FRAME,
        Lang::Zh => ZH_FRAME,
        Lang::Ko => KO_FRAME,
        Lang::Ar => AR_FRAME,
        Lang::Hi => HI_FRAME,
        Lang::El => EL_FRAME,
        Lang::He => HE_FRAME,
        Lang::Th => TH_FRAME,
        Lang::Und => EN_FRAME,
    }
}

/// True when `text` opens with a frame word of `lang`.
///
/// An undetermined language is planned like an English one, so an undetermined text is tested
/// against the English frame words.
#[must_use]
pub fn starts_with_frame_word(text: &str, lang: Lang) -> bool {
    let words = frame_words(lang);
    let first = first_token(text);
    if first.is_empty() {
        return false;
    }
    if words.iter().any(|word| *word == first) {
        return true;
    }
    if !space_delimited(lang) {
        // No spaces between the words: a frame word glued to the next word still opens the
        // text.
        return words.iter().any(|word| first.starts_with(word));
    }
    false
}

/// True when the language separates its words with spaces.
fn space_delimited(lang: Lang) -> bool {
    !matches!(lang, Lang::Ja | Lang::Zh | Lang::Th)
}

/// The Unicode scripts this detector knows by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    Han,
    Kana,
    Hangul,
    Cyrillic,
    Arabic,
    Devanagari,
    Greek,
    Hebrew,
    Thai,
}

impl Script {
    /// The language a script stands for on its own.
    const fn lang(self) -> Lang {
        match self {
            Self::Latin => Lang::En,
            Self::Han => Lang::Zh,
            Self::Kana => Lang::Ja,
            Self::Hangul => Lang::Ko,
            Self::Cyrillic => Lang::Ru,
            Self::Arabic => Lang::Ar,
            Self::Devanagari => Lang::Hi,
            Self::Greek => Lang::El,
            Self::Hebrew => Lang::He,
            Self::Thai => Lang::Th,
        }
    }

    /// The name of the signal, as it appears in a plan's trace.
    const fn source(self) -> &'static str {
        match self {
            Self::Latin => "script:latin",
            Self::Han => "script:han",
            Self::Kana => "script:kana",
            Self::Hangul => "script:hangul",
            Self::Cyrillic => "script:cyrillic",
            Self::Arabic => "script:arabic",
            Self::Devanagari => "script:devanagari",
            Self::Greek => "script:greek",
            Self::Hebrew => "script:hebrew",
            Self::Thai => "script:thai",
        }
    }
}

/// The script a character belongs to, or `None` when it belongs to none of them.
fn script_of(c: char) -> Option<Script> {
    let cp = c as u32;
    Some(match cp {
        0x0041..=0x005A | 0x0061..=0x007A | 0x00C0..=0x024F | 0x1E00..=0x1EFF => Script::Latin,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2A6DF => Script::Han,
        0x3040..=0x309F | 0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Script::Kana,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF => Script::Hangul,
        0x0400..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => Script::Cyrillic,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            Script::Arabic
        }
        0x0900..=0x097F | 0xA8E0..=0xA8FF => Script::Devanagari,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => Script::Greek,
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => Script::Hebrew,
        0x0E00..=0x0E7F => Script::Thai,
        _ => return None,
    })
}

/// How many letters of `text` each script holds.
struct ScriptCounts {
    latin: usize,
    han: usize,
    kana: usize,
    hangul: usize,
    cyrillic: usize,
    arabic: usize,
    devanagari: usize,
    greek: usize,
    hebrew: usize,
    thai: usize,
}

impl ScriptCounts {
    /// Counts the letters of `text` per script.
    fn of(text: &str) -> Self {
        let mut counts = Self {
            latin: 0,
            han: 0,
            kana: 0,
            hangul: 0,
            cyrillic: 0,
            arabic: 0,
            devanagari: 0,
            greek: 0,
            hebrew: 0,
            thai: 0,
        };
        for c in text.chars() {
            if !c.is_alphabetic() {
                continue;
            }
            match script_of(c) {
                Some(Script::Latin) => counts.latin += 1,
                Some(Script::Han) => counts.han += 1,
                Some(Script::Kana) => counts.kana += 1,
                Some(Script::Hangul) => counts.hangul += 1,
                Some(Script::Cyrillic) => counts.cyrillic += 1,
                Some(Script::Arabic) => counts.arabic += 1,
                Some(Script::Devanagari) => counts.devanagari += 1,
                Some(Script::Greek) => counts.greek += 1,
                Some(Script::Hebrew) => counts.hebrew += 1,
                Some(Script::Thai) => counts.thai += 1,
                None => {}
            }
        }
        counts
    }

    /// How many letters the text holds in all.
    fn total(&self) -> usize {
        self.latin
            + self.han
            + self.kana
            + self.hangul
            + self.cyrillic
            + self.arabic
            + self.devanagari
            + self.greek
            + self.hebrew
            + self.thai
    }

    /// The script that holds the most letters, apart from Latin and Kana, which are handled on
    /// their own.
    fn dominant_non_latin(&self) -> Option<(Script, usize)> {
        let candidates = [
            (Script::Hangul, self.hangul),
            (Script::Han, self.han),
            (Script::Cyrillic, self.cyrillic),
            (Script::Arabic, self.arabic),
            (Script::Devanagari, self.devanagari),
            (Script::Greek, self.greek),
            (Script::Hebrew, self.hebrew),
            (Script::Thai, self.thai),
        ];
        candidates
            .iter()
            .copied()
            .filter(|(_, count)| *count > 0)
            .max_by_key(|(_, count)| *count)
    }
}

/// The Latin-script languages the detector scores.
const LATIN_LANGUAGES: &[Lang] = &[
    Lang::En,
    Lang::Es,
    Lang::Fr,
    Lang::De,
    Lang::Pt,
    Lang::It,
    Lang::Id,
    Lang::Tr,
];

/// The in-repo detector, without a hint.
fn detect_heuristic(text: &str) -> (Lang, &'static str) {
    let counts = ScriptCounts::of(text);
    if counts.total() == 0 {
        return (Lang::Und, "no-letters");
    }
    // Kana is a decisive marker: it appears in Japanese and in almost nothing else. Kanji
    // alone is Chinese, so a text that mixes the two is Japanese.
    if counts.kana > 0 && counts.kana + counts.han >= counts.latin {
        return (Lang::Ja, "script:kana");
    }
    if let Some((script, count)) = counts.dominant_non_latin() {
        if count > counts.latin {
            return (script.lang(), script.source());
        }
    }
    latin_by_stopwords(text)
}

/// Decides a Latin-script text by its closed-class words.
fn latin_by_stopwords(text: &str) -> (Lang, &'static str) {
    let tokens = tokens(text);
    let mut best: Option<(Lang, usize, usize)> = None;
    let mut runner_up = 0usize;
    for &lang in LATIN_LANGUAGES {
        let hits = count_hits(&tokens, stopwords(lang));
        let score = hits
            + if lang == Lang::Tr {
                turkish_bonus(text)
            } else {
                0
            };
        match best {
            None => best = Some((lang, hits, score)),
            Some((_, _, best_score)) => {
                if score > best_score {
                    runner_up = best_score;
                    best = Some((lang, hits, score));
                } else if score > runner_up {
                    runner_up = score;
                }
            }
        }
    }
    let Some((lang, hits, score)) = best else {
        return (Lang::Und, "no-stopword-signal");
    };
    if hits < MIN_HITS {
        return (Lang::Und, "no-stopword-signal");
    }
    if score - runner_up < MIN_MARGIN {
        return (Lang::Und, "ambiguous-stopword-margin");
    }
    (lang, "stopword-margin")
}

/// The bonus Turkish earns from a letter no other scored language uses.
fn turkish_bonus(text: &str) -> usize {
    let mut markers = 0usize;
    for c in text.chars() {
        if matches!(c, 'ı' | 'İ' | 'ğ' | 'Ğ' | 'ş' | 'Ş') {
            markers += 1;
        }
    }
    if markers > 0 {
        TURKISH_MARKER_BONUS
    } else {
        0
    }
}

/// The lowercased words of `text`: maximal runs of alphanumeric characters.
fn tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            current.extend(c.to_lowercase());
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The first word of `text`, lowercased. Empty when the text holds no letter or digit.
fn first_token(text: &str) -> String {
    let mut current = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            current.extend(c.to_lowercase());
        } else if !current.is_empty() {
            break;
        }
    }
    current
}

/// How many distinct words of `list` the tokens hold.
fn count_hits(tokens: &[String], list: &[&str]) -> usize {
    let mut seen: Vec<&str> = Vec::new();
    for token in tokens {
        let word = token.as_str();
        if list.contains(&word) && !seen.contains(&word) {
            seen.push(word);
        }
    }
    seen.len()
}

const EN_STOPWORDS: &[&str] = &[
    "the", "a", "an", "of", "to", "in", "on", "is", "are", "was", "were", "be", "been", "and",
    "or", "but", "not", "this", "that", "these", "those", "it", "its", "as", "at", "by", "for",
    "from", "with", "about", "into", "than", "then", "there", "their", "they", "we", "you", "if",
    "so", "such", "also", "have", "has", "had", "can", "could", "will", "would", "should", "may",
    "might", "must", "what", "which", "who", "how", "why", "when", "where", "does", "do", "did",
    "more", "most", "some", "any", "all", "each", "every", "yes", "very", "just", "only", "over",
    "under", "between", "through", "during", "before", "after", "because", "while", "please",
];

const ES_STOPWORDS: &[&str] = &[
    "el", "la", "los", "las", "un", "una", "unos", "unas", "de", "del", "al", "en", "con", "por",
    "para", "que", "qué", "como", "cómo", "y", "e", "o", "u", "ni", "pero", "si", "sí", "cuando",
    "cuándo", "donde", "dónde", "quién", "cuál", "cuánto", "porque", "más", "muy", "ya", "todo",
    "todos", "toda", "todas", "otro", "otra", "este", "esta", "esto", "esa", "ese", "es", "son",
    "está", "están", "hay", "ha", "han", "no", "se", "su", "sus", "le", "les", "lo", "sin",
    "sobre", "entre", "también", "cada", "aquí", "allí", "así", "desde", "hasta", "contra",
    "durante", "fue", "sea", "puede", "pueden", "tiene", "tienen",
];

const FR_STOPWORDS: &[&str] = &[
    "le", "les", "la", "un", "une", "des", "du", "de", "au", "aux", "en", "et", "est", "sont",
    "était", "dans", "pour", "avec", "sur", "ce", "cette", "ces", "que", "qui", "quoi", "ne",
    "pas", "plus", "très", "tout", "tous", "toute", "nous", "vous", "ils", "elles", "on", "y",
    "où", "quand", "comment", "pourquoi", "quel", "quelle", "sans", "sous", "entre", "depuis",
    "aussi", "même", "car", "donc", "alors", "son", "sa", "ses", "leur", "mon", "ma", "mes", "ton",
    "ta", "tes", "nos", "vos", "fait", "faire", "être", "avoir", "été", "à", "a", "puis", "ainsi",
    "tandis", "contre", "selon", "dont", "telle", "quelque", "chaque", "autre", "rien", "jamais",
    "toujours", "encore", "déjà", "peut",
];

const DE_STOPWORDS: &[&str] = &[
    "der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "eines",
    "und", "oder", "aber", "nicht", "ist", "sind", "war", "waren", "sein", "hat", "hatte", "haben",
    "habt", "werden", "wird", "wurde", "kann", "können", "muss", "müssen", "soll", "sollen",
    "will", "wollen", "zu", "zum", "zur", "von", "vom", "mit", "ohne", "für", "auf", "aus", "bei",
    "nach", "über", "unter", "vor", "zwischen", "durch", "gegen", "um", "als", "wie", "was",
    "wenn", "weil", "dass", "wo", "wer", "wann", "warum", "welche", "dieser", "diese", "dieses",
    "jeder", "jede", "jedes", "auch", "noch", "nur", "schon", "immer", "sehr", "in",
];

const PT_STOPWORDS: &[&str] = &[
    "o", "os", "as", "um", "uma", "uns", "umas", "de", "do", "da", "dos", "das", "em", "no", "na",
    "nos", "nas", "por", "pelo", "pela", "para", "com", "que", "como", "e", "ou", "mas", "se",
    "sem", "sob", "sobre", "entre", "até", "desde", "durante", "após", "não", "sim", "já", "ainda",
    "muito", "também", "mais", "menos", "todo", "toda", "todos", "todas", "outro", "outra", "este",
    "esta", "isto", "isso", "aquele", "aquela", "aquilo", "esse", "essa", "é", "são", "foi", "ser",
    "estar", "tem", "têm", "há", "você", "nós", "eu", "tu", "ele", "ela", "eles", "elas", "seu",
    "sua", "meu", "minha", "qual", "quanto", "quando", "onde", "quem", "porque", "porém", "cada",
    "qualquer", "mesmo",
];

const IT_STOPWORDS: &[&str] = &[
    "il", "lo", "la", "i", "gli", "le", "un", "uno", "una", "di", "del", "della", "dei", "degli",
    "delle", "e", "che", "chi", "come", "per", "con", "su", "sul", "sulla", "tra", "fra", "non",
    "più", "ma", "se", "ci", "ne", "io", "tu", "lui", "lei", "noi", "voi", "loro", "sono", "è",
    "essere", "avere", "ha", "hanno", "questo", "questa", "questi", "queste", "quello", "quella",
    "suo", "sua", "nel", "nella", "nei", "nelle", "dove", "quando", "perché", "anche", "cosa",
    "qual", "quale", "tutto", "tutti", "tutta", "tutte", "ogni", "dopo", "prima", "già", "ancora",
    "solo", "molto", "meno", "sempre", "mai", "qui", "là", "me", "vi",
];

const ID_STOPWORDS: &[&str] = &[
    "yang",
    "dan",
    "di",
    "dari",
    "untuk",
    "dengan",
    "pada",
    "itu",
    "ini",
    "adalah",
    "dalam",
    "akan",
    "tidak",
    "atau",
    "juga",
    "sebagai",
    "oleh",
    "bisa",
    "sudah",
    "apa",
    "bagaimana",
    "mengapa",
    "siapa",
    "kapan",
    "mana",
    "cari",
    "tampilkan",
    "jelaskan",
    "daftar",
    "banyak",
    "semua",
    "satu",
    "dua",
    "serta",
    "hingga",
    "karena",
    "jika",
    "sampai",
    "lalu",
    "masih",
    "saja",
    "hanya",
    "yaitu",
    "bahwa",
];

const TR_STOPWORDS: &[&str] = &[
    "bir", "ve", "ile", "için", "de", "da", "bu", "şu", "ne", "mi", "mı", "mu", "mü", "nasıl",
    "neden", "hangi", "kim", "kaç", "olarak", "ancak", "daha", "çok", "sonra", "göre", "kadar",
    "ise", "her", "bazı", "bana", "sana", "biz", "siz", "onlar", "ben", "sen", "o", "şey", "gibi",
    "veya", "ya", "hem", "tüm", "çünkü", "artık", "bile", "diye",
];

const RU_STOPWORDS: &[&str] = &[
    "и",
    "в",
    "не",
    "на",
    "что",
    "с",
    "по",
    "как",
    "это",
    "для",
    "но",
    "из",
    "у",
    "же",
    "то",
    "все",
    "так",
    "его",
    "от",
    "до",
    "к",
    "а",
    "также",
    "быть",
    "если",
    "или",
    "который",
    "этот",
    "более",
    "уже",
    "ли",
    "бы",
    "их",
    "где",
    "какой",
    "когда",
    "почему",
];

const JA_STOPWORDS: &[&str] = &[
    "の", "に", "は", "を", "が", "と", "で", "も", "から", "まで",
];

const ZH_STOPWORDS: &[&str] = &["的", "了", "和", "是", "在", "有", "对", "与", "或", "也"];

const KO_STOPWORDS: &[&str] = &["이", "그", "저", "는", "을", "를", "에", "의", "와", "과"];

const AR_STOPWORDS: &[&str] = &[
    "في", "من", "على", "إلى", "عن", "مع", "هذا", "التي", "الذي", "ما",
];

const HI_STOPWORDS: &[&str] = &["के", "का", "की", "को", "में", "से", "पर", "यह", "वह", "है"];

const EL_STOPWORDS: &[&str] = &[
    "και", "το", "της", "των", "στο", "για", "με", "που", "δεν", "να",
];

const HE_STOPWORDS: &[&str] = &["של", "את", "על", "עם", "זה", "הוא", "היא", "לא", "כי", "גם"];

const TH_STOPWORDS: &[&str] = &["และ", "ของ", "ใน", "การ", "ที่", "กับ", "เป็น", "มี", "ได้", "ไม่"];

const EN_FRAME: &[&str] = &[
    "what",
    "which",
    "how",
    "why",
    "who",
    "whom",
    "whose",
    "when",
    "where",
    "whether",
    "find",
    "show",
    "list",
    "explain",
    "describe",
    "compare",
    "summarize",
    "summarise",
    "search",
    "tell",
    "give",
    "define",
    "identify",
    "analyse",
    "analyze",
    "provide",
    "name",
    "suggest",
    "recommend",
    "demonstrate",
    "does",
    "do",
    "is",
    "are",
    "can",
    "could",
    "will",
    "would",
    "should",
    "please",
    "help",
];

const ES_FRAME: &[&str] = &[
    "qué",
    "cuál",
    "cuáles",
    "cómo",
    "por",
    "quién",
    "quiénes",
    "cuándo",
    "dónde",
    "buscar",
    "busca",
    "muestra",
    "mostrar",
    "lista",
    "listar",
    "explica",
    "explicar",
    "describe",
    "describir",
    "compara",
    "comparar",
    "resume",
    "resumir",
    "define",
    "definir",
    "haz",
    "dame",
    "es",
    "son",
    "hay",
    "puedes",
];

const FR_FRAME: &[&str] = &[
    "quel",
    "quelle",
    "comment",
    "pourquoi",
    "qui",
    "quand",
    "où",
    "trouve",
    "trouver",
    "montre",
    "montrer",
    "liste",
    "lister",
    "explique",
    "expliquer",
    "décris",
    "décrire",
    "compare",
    "comparer",
    "résume",
    "résumer",
    "définis",
    "définir",
    "est",
    "sont",
    "peux",
];

const DE_FRAME: &[&str] = &[
    "was",
    "wie",
    "warum",
    "wer",
    "wann",
    "wo",
    "finde",
    "zeige",
    "liste",
    "erkläre",
    "beschreibe",
    "vergleiche",
    "fasse",
    "kannst",
    "gib",
    "nenne",
    "ist",
    "sind",
];

const PT_FRAME: &[&str] = &[
    "qual", "como", "porque", "quem", "quando", "onde", "encontre", "mostre", "liste", "explique",
    "descreva", "compare", "resuma", "defina", "é", "são", "pode",
];

const IT_FRAME: &[&str] = &[
    "che",
    "come",
    "perché",
    "chi",
    "quando",
    "dove",
    "trova",
    "mostra",
    "elenca",
    "spiega",
    "descrivi",
    "confronta",
    "riassumi",
    "definisci",
    "è",
    "sono",
    "puoi",
];

const TR_FRAME: &[&str] = &[
    "ne",
    "nasıl",
    "neden",
    "kim",
    "hangi",
    "nerede",
    "kaç",
    "bul",
    "göster",
    "listele",
    "açıkla",
    "tanımla",
    "karşılaştır",
    "özetle",
    "mi",
    "mı",
    "mu",
    "mü",
];

const ID_FRAME: &[&str] = &[
    "apa",
    "bagaimana",
    "mengapa",
    "siapa",
    "kapan",
    "mana",
    "cari",
    "tampilkan",
    "jelaskan",
    "daftar",
    "sebutkan",
    "bandingkan",
    "ringkas",
    "adalah",
];

const RU_FRAME: &[&str] = &[
    "что",
    "как",
    "почему",
    "кто",
    "когда",
    "где",
    "какой",
    "найди",
    "покажи",
    "перечисли",
    "объясни",
    "сравни",
];

const JA_FRAME: &[&str] = &[
    "何",
    "どう",
    "なぜ",
    "誰",
    "いつ",
    "どこ",
    "検索",
    "見せて",
    "リスト",
    "説明",
    "教えて",
    "比較",
    "要約",
    "とは",
];

const ZH_FRAME: &[&str] = &[
    "什么",
    "怎么",
    "怎样",
    "为什么",
    "谁",
    "何时",
    "哪里",
    "查找",
    "显示",
    "列出",
    "解释",
    "比较",
    "总结",
    "什么是",
];

const KO_FRAME: &[&str] = &[
    "무엇",
    "어떻게",
    "왜",
    "누구",
    "언제",
    "어디",
    "찾아",
    "보여",
    "목록",
    "설명",
];

const AR_FRAME: &[&str] = &[
    "ما",
    "كيف",
    "لماذا",
    "من",
    "متى",
    "أين",
    "ابحث",
    "أظهر",
    "قائمة",
    "اشرح",
];

const HI_FRAME: &[&str] = &[
    "क्या",
    "कैसे",
    "क्यों",
    "कौन",
    "कब",
    "कहाँ",
    "खोज",
    "दिखा",
    "सूची",
    "समझा",
];

const EL_FRAME: &[&str] = &[
    "τι",
    "πώς",
    "γιατί",
    "ποιος",
    "πότε",
    "πού",
    "βρες",
    "δείξε",
    "λίστα",
    "εξήγησε",
];

const HE_FRAME: &[&str] = &[
    "מה",
    "איך",
    "למה",
    "מי",
    "מתי",
    "איפה",
    "מצא",
    "הצג",
    "רשימה",
    "הסבר",
];

const TH_FRAME: &[&str] = &[
    "อะไร",
    "อย่างไร",
    "ทำไม",
    "ใคร",
    "เมื่อไร",
    "ที่ไหน",
    "ค้นหา",
    "แสดง",
    "รายการ",
    "อธิบาย",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn lang_of(text: &str) -> Lang {
        detect(text, None).0
    }

    #[test]
    fn the_samples_detect() {
        assert_eq!(
            lang_of("深層学習の研究では、変換器モデルが広く使われています。"),
            Lang::Ja
        );
        assert_eq!(
            lang_of("Türkçe bir dil modeli ile doğal dil işleme nasıl yapılır?"),
            Lang::Tr
        );
        assert_eq!(
            lang_of("Как работает глубокое обучение в современных системах?"),
            Lang::Ru
        );
        assert_eq!(
            lang_of("¿Cómo mejora la normalización de recompensas en el aprendizaje por refuerzo?"),
            Lang::Es
        );
        assert_eq!(
            lang_of("How does GRPO improve reward normalization in reinforcement learning?"),
            Lang::En
        );
    }

    #[test]
    fn the_source_names_the_signal() {
        assert_eq!(detect("Как работает обучение?", None).1, "script:cyrillic");
        assert_eq!(
            detect(
                "How does GRPO improve reward normalization in reinforcement learning?",
                None
            )
            .1,
            "stopword-margin"
        );
        assert_eq!(detect("", None), (Lang::Und, "no-letters"));
        assert_eq!(detect("12345 !!!", None), (Lang::Und, "no-letters"));
    }

    #[test]
    fn an_explicit_hint_wins() {
        assert_eq!(
            detect(
                "How does GRPO improve reward normalization?",
                Some(Lang::Tr)
            ),
            (Lang::Tr, "hint")
        );
        assert_eq!(
            detect("深層学習の研究では", Some(Lang::En)),
            (Lang::En, "hint")
        );
        assert_eq!(detect("", Some(Lang::Es)), (Lang::Es, "hint"));
    }

    #[test]
    fn the_script_decides_outside_the_latin_script() {
        assert_eq!(lang_of("机器学习中的强化学习方法"), Lang::Zh);
        assert_eq!(lang_of("기계 학습의 강화 학습 방법"), Lang::Ko);
        assert_eq!(lang_of("Τι είναι η μηχανική μάθηση;"), Lang::El);
        assert_eq!(lang_of("ما هو التعلم الآلي؟"), Lang::Ar);
        assert_eq!(lang_of("מה למידת מכונה?"), Lang::He);
        assert_eq!(lang_of("मशीन लर्निंग क्या है?"), Lang::Hi);
        assert_eq!(lang_of("การเรียนรู้ของเครื่องคืออะไร"), Lang::Th);
    }

    #[test]
    fn a_text_without_a_signal_is_undetermined() {
        assert_eq!(lang_of(""), Lang::Und);
        assert_eq!(lang_of("   \n\t "), Lang::Und);
        assert_eq!(lang_of("🦀🔥"), Lang::Und);
        assert_eq!(lang_of("1234 5678"), Lang::Und);
    }

    #[test]
    fn a_tie_between_two_languages_is_undetermined() {
        // "la" is an article in Spanish, French and Italian; one word cannot separate them.
        assert_eq!(lang_of("la"), Lang::Und);
        assert_eq!(detect("la", None).1, "ambiguous-stopword-margin");
    }

    #[test]
    fn detection_never_panics_on_multibyte_text() {
        for text in [
            "🦀🔥 emoji only",
            "日本語のテキストです",
            "Ελληνικό κείμενο",
            "한글 텍스트",
            "текст на русском",
            "نص عربي",
            "טקסט עברי",
            "पाठ हिंदी",
            "ข้อความภาษาไทย",
            "\u{200b}\u{200d}\u{feff}",
            "a\u{0301}e\u{0308}i\u{0302}o\u{0300}u\u{0327}",
        ] {
            let (lang, source) = detect(text, None);
            assert!(!source.is_empty());
            assert!(matches!(
                lang,
                Lang::En
                    | Lang::Es
                    | Lang::Fr
                    | Lang::De
                    | Lang::Pt
                    | Lang::It
                    | Lang::Tr
                    | Lang::Id
                    | Lang::Ru
                    | Lang::Ja
                    | Lang::Zh
                    | Lang::Ko
                    | Lang::Ar
                    | Lang::Hi
                    | Lang::El
                    | Lang::He
                    | Lang::Th
                    | Lang::Und
            ));
        }
    }

    #[test]
    fn the_frame_words_are_found_in_every_language() {
        assert!(starts_with_frame_word("How does GRPO work?", Lang::En));
        assert!(starts_with_frame_word("¿Cómo mejora el modelo?", Lang::Es));
        assert!(starts_with_frame_word(
            "Comment fonctionne le modèle ?",
            Lang::Fr
        ));
        assert!(starts_with_frame_word(
            "Wie funktioniert das Modell?",
            Lang::De
        ));
        assert!(starts_with_frame_word("Como funciona o modelo?", Lang::Pt));
        assert!(starts_with_frame_word(
            "Come funziona il modello?",
            Lang::It
        ));
        assert!(starts_with_frame_word("Nasıl çalışır?", Lang::Tr));
        assert!(starts_with_frame_word("Bagaimana cara kerjanya?", Lang::Id));
        assert!(starts_with_frame_word("Как это работает?", Lang::Ru));
        assert!(starts_with_frame_word("何 教师.method", Lang::Ja));
        assert!(starts_with_frame_word("什么是 机器学习?", Lang::Zh));
        assert!(!starts_with_frame_word("GRPO normalization", Lang::En));
        assert!(!starts_with_frame_word("", Lang::En));
    }

    #[test]
    fn an_undetermined_language_is_planned_like_english() {
        // The frame words of an undetermined text are the English ones.
        assert!(starts_with_frame_word("What is GRPO", Lang::Und));
        assert_eq!(frame_words(Lang::Und), frame_words(Lang::En));
    }

    #[test]
    fn a_detector_can_be_swapped_behind_the_trait() {
        struct AlwaysJapanese;
        impl LangDetector for AlwaysJapanese {
            fn detect(&self, _text: &str) -> (Lang, &'static str) {
                (Lang::Ja, "adapter")
            }
        }
        let detector = AlwaysJapanese;
        assert_eq!(
            detect_with(&detector, "How does GRPO work?", None),
            (Lang::Ja, "adapter")
        );
        assert_eq!(
            detect_with(&detector, "How does GRPO work?", Some(Lang::En)),
            (Lang::En, "hint")
        );
        assert_eq!(
            detect_with(&HeuristicDetector, "Как это работает?", None),
            (Lang::Ru, "script:cyrillic")
        );
    }

    #[test]
    fn the_stopword_lists_are_not_empty_for_a_scored_language() {
        for lang in LATIN_LANGUAGES {
            assert!(!stopwords(*lang).is_empty(), "{lang:?} has no stopwords");
        }
        assert!(stopwords(Lang::Und).is_empty());
    }

    #[test]
    fn the_first_token_skips_the_punctuation_in_front() {
        assert_eq!(first_token("¿Cómo funciona?"), "cómo");
        assert_eq!(first_token("  \"quoted\""), "quoted");
        assert_eq!(first_token("..."), "");
    }
}
