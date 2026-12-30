use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BITMAP, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, GetFileAttributesW,
    INVALID_FILE_ATTRIBUTES,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_INCACHEONLY, SIIGBF_RESIZETOFIT,
};
use windows::core::{Error, HSTRING, Owned, Result};

use crate::com::Com;
use crate::everything::Item;
use crate::gfx::{Icon, bgra};
use crate::window;

pub struct Want {
    pub key: String,
    pub source: String,
    pub thumbnail: bool,
}

const THUMBNAILS: [&str; 19] = [
    "png", "jpg", "jpeg", "jfif", "webp", "gif", "bmp", "tif", "tiff", "heic", "avif", "psd", "mp4", "mkv", "mov",
    "avi", "webm", "wmv", "m4v",
];
const OWN_ICON: [&str; 7] = ["exe", "lnk", "ico", "url", "msi", "cur", "scr"];

pub fn want(item: &Item) -> Want {
    let source = item.path();
    if item.folder {
        if item.parent.is_empty() {
            return Want { key: source.clone(), source, thumbnail: false };
        }
        let plain = std::env::var("SystemRoot").unwrap_or(source);
        return Want { key: "folder".into(), source: plain, thumbnail: false };
    }
    let ext = item.name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let thumbnail = THUMBNAILS.contains(&ext.as_str());
    let key = if thumbnail || OWN_ICON.contains(&ext.as_str()) { source.clone() } else { format!("*.{ext}") };
    Want { key, source, thumbnail }
}

const LIMIT: usize = 400;
const PAUSE: Duration = Duration::from_millis(40);

const RECENT: Duration = Duration::from_secs(1);

struct Cached {
    icon: Option<Icon>,
    used: Instant,
}

type Cache = HashMap<String, Cached>;
type Ready = Arc<Mutex<Cache>>;

#[derive(Default)]
pub struct Icons {
    ready: Ready,
    asked: HashSet<String>,
    worker: Option<Worker>,
}

struct Worker {
    queue: Sender<(Want, i32)>,
    stop: Arc<AtomicBool>,
}

impl Icons {
    fn worker(&mut self) -> &Worker {
        self.worker.get_or_insert_with(|| {
            let (queue, wanted) = channel();
            let stop = Arc::new(AtomicBool::new(false));
            let (out, stopped) = (self.ready.clone(), stop.clone());
            let _ = std::thread::Builder::new()
                .name("icons".into())
                .stack_size(512 * 1024)
                .spawn(move || work(&wanted, &out, &stopped));
            Worker { queue, stop }
        })
    }

    pub fn forget(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.stop.store(true, Ordering::Relaxed);
        }
        let mut ready = self.ready.lock().unwrap();
        keep_common(&mut ready, &mut self.asked);
        ready.shrink_to_fit();
    }

    pub fn with<R>(&mut self, want: Want, size: i32, draw: impl FnOnce(&Icon) -> R) -> Option<R> {
        let mut ready = self.ready.lock().unwrap();
        let known = ready.get_mut(&want.key);
        let failed = known.is_some();
        if let Some(cached) = known {
            cached.used = Instant::now();
            if let Some(icon) = &cached.icon {
                return Some(draw(icon));
            }
        }
        if ready.len() > LIMIT {
            drop_old(&mut ready, &mut self.asked);
        }
        drop(ready);
        let ask = if failed { &want.source } else { &want.key };
        if self.asked.insert(ask.clone()) {
            let _ = self.worker().queue.send((want, size));
        }
        None
    }
}

fn common(key: &str) -> bool {
    key.starts_with("shell:") || key.starts_with("*.") || key == "folder"
}

fn drop_old(ready: &mut Cache, asked: &mut HashSet<String>) {
    ready.retain(|key, cached| {
        let keep = common(key) || cached.used.elapsed() < RECENT;
        if !keep {
            asked.remove(key);
        }
        keep
    });
}

fn keep_common(ready: &mut Cache, asked: &mut HashSet<String>) {
    ready.retain(|key, cached| cached.icon.is_some() && common(key));
    if ready.len() > LIMIT {
        ready.clear();
    }
    *asked = ready.keys().cloned().collect();
}

fn work(wanted: &Receiver<(Want, i32)>, ready: &Ready, stop: &AtomicBool) {
    let _com = Com::new();
    let mut waiting = Vec::new();
    let mut shown = Instant::now();
    loop {
        waiting.extend(wanted.try_iter());
        let Some((want, size)) = waiting.pop().or_else(|| wanted.recv().ok()) else { return };
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let icon = load(&want.source, size, want.thumbnail).ok();
        let mut ready = ready.lock().unwrap();
        if icon.is_some() || !ready.contains_key(&want.key) {
            ready.insert(want.key, Cached { icon, used: Instant::now() });
        }
        drop(ready);
        if waiting.is_empty() || shown.elapsed() > PAUSE {
            window::post(window::WM_ICON);
            shown = Instant::now();
        }
    }
}

fn load(source: &str, size: i32, thumbnail: bool) -> Result<Icon> {
    const SETTINGS: &str =
        "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
    let source = if source.starts_with("ms-settings:") { SETTINGS } else { source };
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(source), None)?;
        let get = |flags| factory.GetImage(SIZE { cx: size, cy: size }, flags);
        let bitmap = if !thumbnail {
            get(SIIGBF_ICONONLY)
        } else if in_cloud(source) {
            get(SIIGBF_RESIZETOFIT | SIIGBF_INCACHEONLY).or_else(|_| get(SIIGBF_ICONONLY))
        } else {
            get(SIIGBF_RESIZETOFIT)
        };
        pixels(*Owned::new(bitmap?))
    }
}

fn in_cloud(path: &str) -> bool {
    let known = unsafe { GetFileAttributesW(&HSTRING::from(path)) };
    known != INVALID_FILE_ATTRIBUTES
        && known & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS).0
            != 0
}

fn pixels(bitmap: HBITMAP) -> Result<Icon> {
    let mut info = BITMAP::default();
    let got = unsafe { GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut info).cast())) };
    let (w, h) = (info.bmWidth, info.bmHeight.abs());
    if got == 0 || !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
        return Err(Error::empty());
    }
    let mut bytes = vec![0u8; (w * h * 4) as usize];
    let mut request = bgra(w, h);
    let lines = unsafe {
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(bytes.as_mut_ptr().cast()), &mut request, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        lines
    };
    if lines == 0 {
        return Err(Error::empty());
    }
    let pixels = bytes.as_chunks_mut::<4>().0;
    if pixels.iter().all(|p| p[3] == 0) {
        pixels.iter_mut().for_each(|p| p[3] = 255);
    } else if pixels.iter().any(|p| p[..3].iter().any(|&c| c > p[3])) {
        for p in pixels {
            let a = u16::from(p[3]);
            p[..3].iter_mut().for_each(|c| *c = (u16::from(*c) * a / 255) as u8);
        }
    }
    Ok(Icon { width: w as u32, height: h as u32, bgra: bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_cache_keeps_what_is_on_screen() {
        let old = Instant::now().checked_sub(RECENT * 2).unwrap();
        let cached = |used| Cached { icon: None, used };
        let mut ready: Cache = (0..LIMIT).map(|i| (format!("C:\\{i}.png"), cached(old))).collect();
        ready.insert("C:\\seen.png".into(), cached(Instant::now()));
        ready.insert("*.txt".into(), cached(old));
        let mut asked: HashSet<String> = ready.keys().cloned().chain(["C:\\queued.png".into()]).collect();
        drop_old(&mut ready, &mut asked);
        let mut left: Vec<_> = ready.keys().map(String::as_str).collect();
        left.sort_unstable();
        assert_eq!(left, ["*.txt", "C:\\seen.png"]);
        assert!(asked.len() == 3 && asked.contains("C:\\queued.png"));
    }
}
