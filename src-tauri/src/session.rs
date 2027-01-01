//! Remembers listed programs and the latest leftover scan, so the window only ever sends ids.

use crate::error::{AppError, AppResult, ErrorCode};
use crate::leftovers::{Leftover, Target};
use crate::scanner::{AppInfo, AppKey};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Default)]
struct Inner {
    /// Kept after removal, because the registry no longer describes the program by then.
    known: HashMap<AppKey, AppInfo>,
    scan: u64,
    last_item: u64,
    removed: Option<AppInfo>,
    items: HashMap<u64, Target>,
}

#[derive(Default)]
pub struct Session(Mutex<Inner>);

fn stale() -> AppError {
    AppError::new(ErrorCode::Stale, "This list is out of date, scan again")
}

impl Session {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn remember<'a>(&self, apps: impl IntoIterator<Item = &'a AppInfo>) {
        let mut inner = self.lock();
        for app in apps {
            inner.known.insert(app.key(), app.clone());
        }
    }

    /// Starts a scan and drops the results of the previous one.
    pub fn begin_scan(&self, key: &AppKey) -> AppResult<(u64, AppInfo)> {
        let mut inner = self.lock();
        inner.scan += 1;
        inner.items.clear();
        inner.removed = None;
        let app = inner
            .known
            .get(key)
            .cloned()
            .ok_or_else(|| AppError::not_found("This program is not in the list"))?;
        Ok((inner.scan, app))
    }

    /// Stores the results and returns the id of each. Fails if a newer scan has started.
    pub fn finish_scan(&self, scan: u64, app: AppInfo, found: &[Leftover]) -> AppResult<Vec<u64>> {
        let mut inner = self.lock();
        if inner.scan != scan {
            return Err(stale());
        }
        inner.removed = Some(app);
        let mut ids = Vec::new();
        for leftover in found {
            inner.last_item += 1;
            let id = inner.last_item;
            inner.items.insert(id, leftover.target.clone());
            ids.push(id);
        }
        Ok(ids)
    }

    pub fn item(&self, id: u64) -> AppResult<(AppInfo, Target)> {
        let inner = self.lock();
        match (&inner.removed, inner.items.get(&id)) {
            (Some(app), Some(target)) => Ok((app.clone(), target.clone())),
            _ => Err(stale()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::testing::app;
    use crate::registry::Hive;

    fn leftover() -> Leftover {
        Leftover {
            target: Target::Key {
                hive: Hive::Hkcu,
                path: "SOFTWARE\\Foobar".into(),
            },
            description: "",
        }
    }

    #[test]
    fn ids_from_an_older_scan_are_refused() {
        let session = Session::default();
        let app = app("Foobar", "");
        session.remember([&app]);
        assert_eq!(session.item(1).unwrap_err().code, ErrorCode::Stale);

        let (scan, info) = session.begin_scan(&app.key()).unwrap();
        let old = session.finish_scan(scan, info, &[leftover()]).unwrap()[0];
        assert!(session.item(old).is_ok());

        let (scan, info) = session.begin_scan(&app.key()).unwrap();
        assert_eq!(session.item(old).unwrap_err().code, ErrorCode::Stale);
        let new = session.finish_scan(scan, info, &[leftover()]).unwrap()[0];
        assert_ne!(old, new);
        assert!(session.item(new).is_ok());
        assert_eq!(session.item(old).unwrap_err().code, ErrorCode::Stale);
    }

    #[test]
    fn a_slow_scan_cannot_replace_a_newer_one() {
        let session = Session::default();
        let app = app("Foobar", "");
        session.remember([&app]);
        let (first, info) = session.begin_scan(&app.key()).unwrap();
        session.begin_scan(&app.key()).unwrap();
        let result = session.finish_scan(first, info, &[leftover()]);
        assert_eq!(result.unwrap_err().code, ErrorCode::Stale);
    }

    #[test]
    fn unknown_programs_cannot_be_scanned() {
        let key = app("Foobar", "").key();
        let error = Session::default().begin_scan(&key).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
    }
}
