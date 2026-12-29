use std::ops::Range;

use crate::everything::Item;
use crate::lang::t;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Filter {
    #[default]
    All,
    Apps,
    Folders,
    Documents,
    Pictures,
    Video,
    Audio,
    Archives,
}

impl Filter {
    pub const ALL: [Filter; 8] = [
        Self::All,
        Self::Apps,
        Self::Folders,
        Self::Documents,
        Self::Pictures,
        Self::Video,
        Self::Audio,
        Self::Archives,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => t("Все", "All"),
            Self::Apps => t("Приложения", "Apps"),
            Self::Folders => t("Папки", "Folders"),
            Self::Documents => t("Документы", "Documents"),
            Self::Pictures => t("Изображения", "Pictures"),
            Self::Video => t("Видео", "Videos"),
            Self::Audio => t("Музыка", "Music"),
            Self::Archives => t("Архивы", "Archives"),
        }
    }

    fn search(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Apps => "file: ext:exe;msi;bat;cmd;ps1",
            Self::Folders => "folder:",
            Self::Documents => {
                "file: ext:pdf;doc;docx;docm;dot;dotx;rtf;odt;xls;xlsx;xlsm;xlsb;csv;ods;ppt;pptx;pptm;pps;ppsx;odp;txt;md;epub;djvu;fb2;mobi;chm;one;vsdx;tex"
            }
            Self::Pictures => {
                "file: ext:png;jpg;jpeg;jfif;webp;gif;bmp;tif;tiff;svg;ico;heic;heif;avif;jxl;psd;psb;ai;eps;raw;dng;cr2;cr3;nef;arw;orf;rw2;tga;dds;exr;hdr;xcf;kra"
            }
            Self::Video => "file: ext:mp4;mkv;mov;avi;webm;wmv;flv;m4v;mpg;mpeg;3gp;m2ts;mts;vob;ogv",
            Self::Audio => "file: ext:mp3;flac;wav;ogg;opus;m4a;aac;wma;aiff;aif;mid;midi;ape;m3u;m3u8",
            Self::Archives => "file: ext:zip;rar;7z;tar;gz;tgz;bz2;xz;zst;iso;cab;img;jar",
        }
    }
}

const NOISE: [&str; 10] = [
    "\\.",
    "\\$recycle.bin\\",
    "\\windows\\",
    "\\appdata\\",
    "\\programdata\\",
    "\\node_modules\\",
    "\\target\\",
    "\\__pycache__\\",
    "\\site-packages\\",
    "\\system volume information\\",
];

const MACHINE: [&str; 26] = [
    "dll", "pdb", "sys", "mui", "lib", "obj", "o", "pyc", "rlib", "rmeta", "d", "map", "manifest", "cat", "dat", "bin",
    "tmp", "lock", "sid", "etl", "pak", "idx", "pack", "meta", "resx", "nupkg",
];

fn advanced(text: &str) -> bool {
    text.contains(['|', '<', '>', '"', '*', '?', '\\', ':', '!'])
}

pub fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter(|w| !w.starts_with('!') && !w.contains(':'))
        .map(|w| w.trim_matches(['"', '*', '<', '>', '|']).to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

pub fn full(text: &str, filter: Filter) -> String {
    let text = text.trim();
    let text = if text.contains('|') { format!("<{text}>") } else { text.to_owned() };
    format!("{} {text}", filter.search()).trim().to_owned()
}

pub fn clean(text: &str, filter: Filter) -> String {
    let noise: Vec<String> = NOISE.iter().map(|dir| format!("!\"{dir}\"")).collect();
    format!("{} {}", full(text, filter), noise.join(" ")).trim().to_owned()
}

pub fn recent(filter: Filter) -> String {
    let kinds = if filter == Filter::All {
        let kinds = [Filter::Documents, Filter::Pictures, Filter::Video, Filter::Audio, Filter::Archives];
        format!("file: ext:{}", kinds.map(|f| f.search().trim_start_matches("file: ext:")).join(";"))
    } else {
        filter.search().to_owned()
    };
    format!("{kinds} {} !\"\\Program Files\"", clean("", Filter::All))
}

pub fn starting(text: &str, filter: Filter) -> Option<String> {
    let first = text.split_whitespace().next()?;
    (!advanced(text)).then(|| format!("startwith:\"{first}\" {}", clean(text, filter)))
}

pub fn exact(text: &str, filter: Filter) -> String {
    let name = text.trim();
    format!("<wfn:\"{name}\"|startwith:\"{name}.\"> {}", clean("", filter))
}

fn noisy(item: &Item) -> bool {
    let path = format!("{}\\", item.path()).to_lowercase();
    NOISE.iter().any(|dir| path.contains(dir))
}

pub fn find(text: &str, word: &str) -> Option<Range<usize>> {
    text.char_indices().find_map(|(start, _)| {
        let mut rest = text[start..].chars();
        let found = word.chars().all(|w| rest.next().is_some_and(|c| c.to_lowercase().eq(w.to_lowercase())));
        found.then(|| start..text.len() - rest.as_str().len())
    })
}

pub fn score(item: &Item, words: &[String], now: u64) -> i64 {
    let name = item.name.to_lowercase();
    let (stem, extension) = name.rsplit_once('.').filter(|_| !item.folder).unwrap_or((&name, ""));
    let phrase = words.join(" ");
    let mut score = if stem == phrase || name == phrase {
        100
    } else if name.starts_with(&phrase) {
        80
    } else {
        let part = |w: &String| match name.find(w.as_str()) {
            Some(0) => 60,
            Some(i) if !name[..i].chars().next_back().is_some_and(char::is_alphanumeric) => 48,
            Some(_) => 30,
            None => 0,
        };
        words.iter().map(part).sum::<i64>() / (words.len().max(1) as i64)
    };
    const DAY: u64 = 864_000_000_000;
    score += match item.modified.map(|at| now.saturating_sub(at) / DAY) {
        Some(0..=1) => 12,
        Some(2..=7) => 9,
        Some(8..=30) => 6,
        Some(31..=365) => 3,
        _ => 0,
    };
    score += i64::from(item.runs.min(10) * 4);
    score -= item.parent.matches('\\').count().min(12) as i64;
    if item.folder {
        score += 4;
    }
    if noisy(item) {
        score -= 60;
    }
    if MACHINE.contains(&extension) {
        score -= 30;
    }
    score
}

pub fn other_layout(text: &str) -> Option<String> {
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";
    let swap = |from: &str, to: &str, c: char| {
        let lower = c.to_lowercase().next()?;
        from.chars().position(|f| f == lower).and_then(|i| to.chars().nth(i))
    };
    const EN_MORE: &str = "{}:\"<>~/?";
    const RU_MORE: &str = "хъжэбюё.,";
    let russian = text.chars().any(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'));
    let (from, to) = if russian { (RU, EN) } else { (EN, RU) };
    let more = |c| if russian { None } else { swap(EN_MORE, RU_MORE, c) };
    let out: String = text.chars().map(|c| swap(from, to, c).or_else(|| more(c)).unwrap_or(c)).collect();
    (out.to_lowercase() != text.to_lowercase()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(parent: &str, name: &str) -> Item {
        Item { name: name.into(), parent: parent.into(), ..Item::default() }
    }

    #[test]
    fn layouts_swap_both_ways() {
        assert_eq!(other_layout("щиы").as_deref(), Some("obs"));
        assert_eq!(other_layout("ghbdtn").as_deref(), Some("привет"));
        assert_eq!(other_layout("42"), None);
        assert_eq!(other_layout(":er").as_deref(), Some("жук"));
        assert_eq!(other_layout("jnx`n/ljr").as_deref(), Some("отчёт.док"));
    }

    #[test]
    fn finds_without_case_in_russian() {
        assert_eq!(find("Мой Отчёт.docx", "отчёт"), Some(7..17));
        assert_eq!(find("abc", "x"), None);
        assert_eq!(find("aab", "ab"), Some(1..3));
    }

    #[test]
    fn the_exact_name_beats_the_noise() {
        let words = words("report");
        let good = score(&item("D:\\Docs", "report.pdf"), &words, 0);
        assert!(good > score(&item("D:\\Docs", "old report.pdf"), &words, 0));
        assert!(good > score(&item("C:\\x\\node_modules\\y", "report.js"), &words, 0));
        assert!(
            score(&item("D:\\Docs", "my report.pdf"), &words, 0) > score(&item("D:\\Docs", "myreport.pdf"), &words, 0)
        );
    }

    #[test]
    fn own_syntax_is_left_alone() {
        assert_eq!(full("a|b", Filter::Folders), "folder: <a|b>");
        assert_eq!(starting("ext:pdf report", Filter::All), None);
        assert_eq!(words("ext:pdf !old Report"), ["report"]);
    }
}
