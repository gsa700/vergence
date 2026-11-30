//! Protection's content blockers in WebKit (Protection milestone 1, step 3):
//! compiled filter lists kept in WebKit's own store on disk, loaded by name,
//! and added to a view's content manager. WebKit then blocks inside its
//! network process, with nothing asked of the service per request.
//!
//! WebKit compiles a list into automata off its main thread and answers on
//! the main loop: [`Store::save`] and [`Store::load`] take a callback, so a
//! compile of the full lists (seconds) never stalls the pages.

use std::cell::RefCell;
use std::ffi::CString;

use crate::ffi::{GError, GPointer};
use crate::platform::{lib, open_lib};

/// A compiled filter (WebKitUserContentFilter), its reference ours.
pub struct Filter(GPointer);

impl Filter {
    pub(crate) fn raw(&self) -> GPointer {
        self.0
    }
}

impl Drop for Filter {
    fn drop(&mut self) {
        // SAFETY: the reference WebKit gave save/load_finish, given back once.
        unsafe { (lib().webkit_user_content_filter_unref)(self.0) };
    }
}

/// WebKit's store of compiled filters, in a folder of its own. WebKit is
/// used from the one thread that first used it (the service's main loop).
pub struct Store(GPointer);

type Done = Box<dyn FnOnce(Result<Filter, String>)>;

/// What a save or load is waiting for: its callback.
struct Pending {
    done: Done,
    load: bool,
}

unsafe extern "C" fn finished(source: GPointer, result: GPointer, data: GPointer) {
    // SAFETY: the box made in save/load, given back here once.
    let p = unsafe { Box::from_raw(data as *mut Pending) };
    let lib = lib();
    let mut err: *mut GError = std::ptr::null_mut();
    // SAFETY: the store and the result WebKit hands its callback.
    let f = unsafe {
        if p.load {
            (lib.webkit_user_content_filter_store_load_finish)(source, result, &mut err)
        } else {
            (lib.webkit_user_content_filter_store_save_finish)(source, result, &mut err)
        }
    };
    let r = if f.is_null() { Err(lib.take_error(err)) } else { Ok(Filter(f)) };
    (p.done)(r);
}

unsafe extern "C" fn removed(source: GPointer, result: GPointer, _: GPointer) {
    let lib = lib();
    let mut err: *mut GError = std::ptr::null_mut();
    // SAFETY: as in `finished`.
    if unsafe { (lib.webkit_user_content_filter_store_remove_finish)(source, result, &mut err) } == 0 {
        let _ = lib.take_error(err);
    }
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).expect("no NUL")
}

impl Store {
    /// The store in `dir` (made if missing).
    pub fn new(dir: &std::path::Path) -> Result<Store, String> {
        let lib = open_lib()?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let d = cstr(&dir.to_string_lossy());
        // SAFETY: a C string; WebKit copies it.
        Ok(Store(unsafe { (lib.webkit_user_content_filter_store_new)(d.as_ptr()) }))
    }

    /// Compiles `json` (a content-blocker rule list) as `id`, replacing any
    /// filter of that name; `done` is called on the main loop.
    pub fn save(&self, id: &str, json: &str, done: impl FnOnce(Result<Filter, String>) + 'static) {
        let lib = lib();
        let i = cstr(id);
        let data = Box::into_raw(Box::new(Pending { done: Box::new(done), load: false })) as GPointer;
        // SAFETY: GLib copies the bytes; the store keeps its own reference to them
        // while it compiles; ours is given back at once.
        unsafe {
            let bytes = (lib.g_bytes_new)(json.as_ptr(), json.len());
            (lib.webkit_user_content_filter_store_save)(
                self.0,
                i.as_ptr(),
                bytes,
                std::ptr::null_mut(),
                finished,
                data,
            );
            (lib.g_bytes_unref)(bytes);
        }
    }

    /// The filter compiled before as `id`.
    pub fn load(&self, id: &str, done: impl FnOnce(Result<Filter, String>) + 'static) {
        let i = cstr(id);
        let data = Box::into_raw(Box::new(Pending { done: Box::new(done), load: true })) as GPointer;
        // SAFETY: as in save.
        unsafe {
            (lib().webkit_user_content_filter_store_load)(self.0, i.as_ptr(), std::ptr::null_mut(), finished, data)
        };
    }

    /// Forgets the filter `id`.
    pub fn remove(&self, id: &str) {
        let i = cstr(id);
        // SAFETY: as in save; nothing to hand over.
        unsafe {
            (lib().webkit_user_content_filter_store_remove)(
                self.0,
                i.as_ptr(),
                std::ptr::null_mut(),
                removed,
                std::ptr::null_mut(),
            )
        };
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: the reference store_new gave.
        unsafe { (lib().g_object_unref)(self.0) };
    }
}

/// A view's content manager: the filters that apply to its pages.
pub struct Manager(GPointer);

impl Manager {
    pub fn new() -> Result<Manager, String> {
        let lib = open_lib()?;
        // SAFETY: no arguments; the reference is ours.
        Ok(Manager(unsafe { (lib.webkit_user_content_manager_new)() }))
    }

    /// WebKit's content manager (for the scriptlets' table).
    pub fn raw(&self) -> GPointer {
        self.0
    }

    pub fn add(&self, f: &Filter) {
        // SAFETY: both alive; WebKit keeps its own reference to the filter.
        unsafe { (lib().webkit_user_content_manager_add_filter)(self.0, f.raw()) };
    }

    pub fn remove(&self, f: &Filter) {
        // SAFETY: as in add.
        unsafe { (lib().webkit_user_content_manager_remove_filter)(self.0, f.raw()) };
    }

    /// Every filter taken out (the scriptlets' scripts are scriptlets.rs's,
    /// chosen as each page starts loading).
    pub fn clear(&self) {
        // SAFETY: alive.
        unsafe { (lib().webkit_user_content_manager_remove_all_filters)(self.0) };
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        // SAFETY: the reference manager_new gave.
        unsafe { (lib().g_object_unref)(self.0) };
    }
}

thread_local! {
    static WAITED: RefCell<Option<Result<Filter, String>>> = const { RefCell::new(None) };
}

/// Runs a save or load to its end on a loop of its own (tools and tests;
/// the service never waits).
pub fn wait(start: impl FnOnce(Box<dyn FnOnce(Result<Filter, String>)>)) -> Result<Filter, String> {
    let lib = lib();
    // SAFETY: GLib's default context; the loop is run here and freed after.
    let lp = unsafe { (lib.g_main_loop_new)(std::ptr::null_mut(), 0) };
    let lp_addr = lp as usize;
    start(Box::new(move |r| {
        WAITED.with(|w| *w.borrow_mut() = Some(r));
        // SAFETY: the loop below, still running.
        unsafe { (crate::platform::lib().g_main_loop_quit)(lp_addr as GPointer) };
    }));
    // SAFETY: as above.
    unsafe { (lib.g_main_loop_run)(lp) };
    WAITED.with(|w| w.borrow_mut().take()).unwrap_or_else(|| Err("no answer".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WebKit's own compiler, when WebKit is at hand and VERGENCE_FILTER_LISTS
    /// names a folder of lists (.txt): a rule it refuses is an error, not a
    /// crash; the real lists compile and load again; one rule list from a
    /// file (VERGENCE_FILTER_JSON) too, for finding a rule WebKit cannot take.
    /// One test: WebKit is used from one thread, and each test has its own.
    #[test]
    fn webkit_compiles_filters() {
        let Some(lists_dir) = std::env::var_os("VERGENCE_FILTER_LISTS") else { return };
        if open_lib().is_err() {
            return;
        }
        let dir = |n: &str| std::env::temp_dir().join(format!("vergence-filter-{n}-{}", std::process::id()));

        // A refused list, in a store that is then freed.
        {
            let store = Store::new(&dir("bad")).unwrap();
            let r =
                wait(|done| store.save("bad", r#"[{"trigger":{"url-filter":"a|b"},"action":{"type":"block"}}]"#, done));
            assert!(r.is_err());
        }
        let _ = std::fs::remove_dir_all(dir("bad"));

        let mut lists = Vec::new();
        for e in std::fs::read_dir(lists_dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "txt") {
                lists.push(vergence_filter::parse(&std::fs::read_to_string(e.path()).unwrap()));
            }
        }
        let refs: Vec<_> = lists.iter().collect();
        let c = vergence_filter::compile(&refs, vergence_filter::compile::MAX_RULES);
        let store = Store::new(&dir("store")).unwrap();
        for (i, json) in c.filters.iter().enumerate() {
            let id = format!("protection-{i}");
            let t = std::time::Instant::now();
            let f = wait(|done| store.save(&id, json, done));
            eprintln!(
                "WebKit compiled {id} ({} bytes) in {:?}: {}",
                json.len(),
                t.elapsed(),
                f.as_ref().err().map_or("ok", |e| e)
            );
            f.unwrap();
            let t = std::time::Instant::now();
            wait(|done| store.load(&id, done)).unwrap();
            eprintln!("loaded again in {:?}", t.elapsed());
        }
        if let Some(path) = std::env::var_os("VERGENCE_FILTER_JSON") {
            let json = std::fs::read_to_string(path).unwrap();
            let r = wait(|done| store.save("file", &json, done));
            eprintln!("the file: {:?}", r.as_ref().err());
        }
        drop(store);
        let _ = std::fs::remove_dir_all(dir("store"));
    }
}
