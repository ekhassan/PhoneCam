//! The paired phones and when each was last used, kept in phones.txt in the user's own profile.

use crate::Res;
use crate::settings::folder;
use phonecam_core::crypto::{Key, new_key};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW,
};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::PWSTR;

#[derive(Debug, Clone, PartialEq)]
pub struct Paired {
    /// Only this phone has it, except for phones that were paired before 0.6: those share one.
    pub key: Key,
    /// Stays the same when the phone is paired again. Empty for older versions of its app.
    id: String,
    /// Empty until it connects for the first time.
    pub name: String,
    /// In seconds since 1970; 0 if it wasn't used since this list exists.
    pub last: u64,
    /// How it was connected then.
    pub cable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Phones {
    /// Tells phones that this is the same PC when they are paired again.
    pub id: String,
    /// The last used one is first.
    pub list: Vec<Paired>,
    /// For the next phone: it is in the code, and what a phone on the cable gets.
    pub next: Key,
}

impl Phones {
    pub fn new() -> Self {
        Self {
            id: to_hex(&new_key()[..4]),
            list: vec![],
            next: new_key(),
        }
    }

    pub fn load() -> Res<Self> {
        let folder = folder()?;
        let read = |name| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        if let Some(known) = Self::from_text(&read("phones.txt")) {
            return Ok(known);
        }
        let mut new = Self::new();
        // Before 0.6 all phones had the same key, in its own file.
        new.list
            .extend(from_hex(read(OLD).trim()).map(|key| Paired {
                key,
                id: String::new(),
                name: String::new(),
                last: 0,
                cable: false,
            }));
        new.save()?;
        Ok(new)
    }

    pub fn save(&self) -> Res<()> {
        let folder = folder()?;
        std::fs::create_dir_all(&folder)?;
        // First next to it, so a full disk can't destroy the keys that are there.
        let new = folder.join("phones.new");
        std::fs::write(&new, self.to_text())?;
        Ok(std::fs::rename(new, folder.join("phones.txt"))?)
    }

    fn to_text(&self) -> String {
        let mut text = format!("id={}\nnext={}", self.id, to_hex(&self.next));
        for p in &self.list {
            let by = if p.cable { "cable" } else { "wifi" };
            // The name is last, because it may contain anything.
            text += &format!(
                "\nphone={};{};{by};{};{}",
                to_hex(&p.key),
                p.last,
                p.id,
                p.name
            );
        }
        text
    }

    /// None if there is no usable list.
    fn from_text(text: &str) -> Option<Self> {
        let mut list = vec![];
        let (mut id, mut next) = (None, None);
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match name {
                "id" => id = Some(value.to_string()),
                "next" => next = from_hex(value),
                "phone" => {
                    let f: Vec<&str> = value.splitn(5, ';').collect();
                    if let &[key, last, by, id, name] = f.as_slice()
                        && let Some(key) = from_hex(key)
                    {
                        list.push(Paired {
                            key,
                            id: id.into(),
                            name: name.into(),
                            last: last.parse().unwrap_or(0),
                            cable: by == "cable",
                        });
                    }
                }
                _ => {}
            }
        }
        let (id, next) = (id?, next?);
        Some(Self { id, list, next })
    }

    /// A phone with this key connected or left. True if it was just paired.
    pub fn used(&mut self, key: Key, cable: bool, now: u64) -> bool {
        let new = key == self.next;
        if new {
            self.next = new_key();
            self.list.push(Paired {
                key,
                id: String::new(),
                name: String::new(),
                last: now,
                cable,
            });
        }
        if let Some(p) = self.list.iter_mut().find(|p| p.key == key) {
            (p.last, p.cable) = (now, cable);
        }
        self.list.sort_by_key(|p| std::cmp::Reverse(p.last));
        new
    }

    /// The phone said who it is. If it was paired before, that is over. True if this was news.
    pub fn named(&mut self, key: Key, id: &str, name: &str) -> bool {
        let clean = |text: &str| text.replace([';', '\n', '\r'], " ");
        let (id, name) = (clean(id), clean(name));
        let Some(p) = self.list.iter_mut().find(|p| p.key == key) else {
            return false;
        };
        if name.is_empty() || (&p.id, &p.name) == (&id, &name) {
            return false;
        }
        (p.id, p.name) = (id.clone(), name);
        self.list
            .retain(|p| p.key == key || id.is_empty() || p.id != id);
        true
    }

    /// Forgets one phone, or all of them, and saves that. None of them can connect any more.
    pub fn forget(&mut self, which: Option<Key>) -> Res<()> {
        let mut left = self.clone();
        left.list.retain(|p| which.is_some_and(|key| p.key != key));
        left.next = new_key();
        left.save()?;
        *self = left;
        // An older version of this app would still let it in.
        if let Ok(old) = folder().map(|f| f.join(OLD))
            && let Ok(text) = std::fs::read_to_string(&old)
            && from_hex(text.trim()).is_some_and(|key| self.list.iter().all(|p| p.key != key))
        {
            let _ = std::fs::remove_file(old);
        }
        Ok(())
    }
}

const OLD: &str = "key.txt";

/// What the pairing picture says.
pub fn pairing_text(key: &Key) -> String {
    format!("PHONECAM1:{}", to_hex(key))
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn from_hex(text: &str) -> Option<Key> {
    let digits: Option<Vec<u8>> = text.chars().map(|c| Some(c.to_digit(16)? as u8)).collect();
    let (pairs, []) = digits.as_ref()?.as_chunks::<2>() else {
        return None;
    };
    let bytes: Vec<u8> = pairs.iter().map(|[a, b]| a << 4 | b).collect();
    bytes.try_into().ok()
}

/// What the phones call this PC.
pub fn pc_name() -> String {
    let mut text = [0u16; 256];
    let mut size = text.len() as u32;
    let to = Some(PWSTR(text.as_mut_ptr()));
    let known = unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, to, &mut size) };
    match known {
        Ok(()) => String::from_utf16_lossy(&text[..size as usize]),
        Err(_) => "PC".into(),
    }
}

pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs())
}

/// "Today at 14:10", "Yesterday at 20:35", "12 December" or "3 May 2025".
pub fn day(then: u64, now: u64) -> String {
    let (Some(at), Some(today)) = (local(then), local(now)) else {
        return String::new();
    };
    let date = |t: &SYSTEMTIME| (t.wYear, t.wMonth, t.wDay);
    let time = format!("{}:{:02}", at.wHour, at.wMinute);
    if date(&at) == date(&today) {
        format!("Today at {time}")
    } else if local(now.saturating_sub(86400)).is_some_and(|t| date(&t) == date(&at)) {
        format!("Yesterday at {time}")
    } else {
        let months = "January February March April May June July August September October November \
                      December";
        let month = months.split_whitespace().nth(at.wMonth as usize - 1);
        let mut text = format!("{} {}", at.wDay, month.unwrap_or_default());
        if at.wYear != today.wYear {
            text += &format!(" {}", at.wYear);
        }
        text
    }
}

fn local(unix: u64) -> Option<SYSTEMTIME> {
    // Windows counts in steps of 100 ns since 1601.
    let ticks = unix.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_survive_as_text() {
        let key = new_key();
        assert_eq!(from_hex(&to_hex(&key)), Some(key));
        assert_eq!(from_hex(&"0".repeat(63)), None);
        assert_eq!(from_hex(&"0".repeat(66)), None);
        assert_eq!(from_hex(&"g".repeat(64)), None);
    }

    #[test]
    fn phones_are_remembered() {
        let mut p = Phones::new();
        let first = p.next;
        assert!(p.used(first, true, 100), "just paired");
        assert_ne!(p.next, first, "every phone gets its own key");
        assert!(p.named(first, "a1", "Pia's;\nphone"));
        assert!(!p.named(first, "a1", "Pia's;\nphone"), "no news");
        let second = p.next;
        p.used(second, false, 200);
        assert!(!p.used(first, false, 300));
        let list = |p: &Phones| p.list.iter().map(|p| p.key).collect::<Vec<_>>();
        assert_eq!(list(&p), [first, second], "the last used one is first");
        assert_eq!((p.list[0].last, p.list[0].cable), (300, false));
        assert_eq!(Phones::from_text(&p.to_text()), Some(p.clone()));

        // The first phone was paired once more: its old key is gone, the other phone stays.
        let again = p.next;
        p.used(again, true, 400);
        p.named(again, "a1", "Pia's phone");
        assert_eq!(list(&p), [again, second]);
        // Two phones that don't say who they are stay apart.
        p.named(second, "", "SM-A217F");
        let third = p.next;
        p.used(third, true, 500);
        p.named(third, "", "SM-A217F");
        assert_eq!(p.list.len(), 3);

        assert!(!p.used([1; 32], true, 600), "a stranger changes nothing");
        assert_eq!(p.list.len(), 3);
        assert_eq!(Phones::from_text("next=12\nid=1"), None);
    }

    #[test]
    fn days_are_named() {
        // Noon here, whatever the time zone.
        let now = now();
        let noon = now - now % 86400 + 43200;
        let at = local(noon).unwrap();
        let noon = noon + 12 * 3600 - at.wHour as u64 * 3600;
        assert!(day(noon, noon).starts_with("Today at 12:"));
        assert!(day(noon - 86400, noon).starts_with("Yesterday at "));
        let old = day(951_825_600, noon); // 29 February 2000, 12:00 UTC
        assert!(old.ends_with(" 2000"), "{old}");
    }
}
