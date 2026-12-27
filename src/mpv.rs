//! Runtime loader for libmpv.
//!
//! The binary does not link libmpv at build time (no `libmpv.so.1` NEEDED
//! entry, no libmpv headers or pkg-config needed). It opens the library with
//! `dlopen` when playback starts, trying the names newer and older
//! distributions use: `libmpv.so.2` (Debian 12+, Ubuntu 24.04+, Fedora, Arch)
//! and `libmpv.so.1` (Ubuntu 22.04), then the plain development name. So one
//! package works on both old and new systems. Set `RUSTYM_LIBMPV` to a full
//! library path to override the search.
//!
//! Only the small part of the mpv client API Rustym uses is wrapped here:
//! create / initialize / terminate, set and get a property, run a command,
//! and turn an error code into a message.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::ptr;
use std::sync::OnceLock;

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// RTLD_NOW on glibc and musl (Linux).
const RTLD_NOW: c_int = 2;

/// `mpv_format` values from client.h.
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;

pub type Result<T> = std::result::Result<T, String>;

/// Opaque libmpv client handle.
#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

/// Function pointers of the loaded libmpv. Internal to this module; the
/// property traits need it in their (hidden) method signatures.
#[doc(hidden)]
pub struct Api {
    create: unsafe extern "C" fn() -> *mut MpvHandle,
    initialize: unsafe extern "C" fn(*mut MpvHandle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut MpvHandle),
    set_property: unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    set_property_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    command: unsafe extern "C" fn(*mut MpvHandle, *mut *const c_char) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
}

// The client API is thread-safe; the function pointers themselves are immutable.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

static API: OnceLock<std::result::Result<Api, String>> = OnceLock::new();

fn api() -> Result<&'static Api> {
    API.get_or_init(load).as_ref().map_err(|e| e.clone())
}

fn dl_error() -> String {
    let p = unsafe { dlerror() };
    if p.is_null() {
        "not found".to_string()
    } else {
        unsafe { CStr::from_ptr(p) }.to_string_lossy().trim().to_string()
    }
}

unsafe fn sym<T>(lib: *mut c_void, name: &str) -> Result<T> {
    let c = CString::new(name).map_err(|_| "symbol name has a NUL byte".to_string())?;
    let p = dlsym(lib, c.as_ptr());
    if p.is_null() {
        return Err(format!("{name} ({})", dl_error()));
    }
    Ok(std::mem::transmute_copy(&p))
}

fn load() -> Result<Api> {
    let mut names: Vec<String> = Vec::new();
    if let Ok(v) = std::env::var("RUSTYM_LIBMPV") {
        if !v.is_empty() {
            names.push(v);
        }
    }
    for n in ["libmpv.so.2", "libmpv.so.1", "libmpv.so"] {
        names.push(n.to_string());
    }
    let mut tried: Vec<String> = Vec::new();
    let mut lib: *mut c_void = ptr::null_mut();
    for name in &names {
        let Ok(c) = CString::new(name.as_str()) else { continue };
        let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
        if !h.is_null() {
            lib = h;
            break;
        }
        tried.push(format!("{name}: {}", dl_error()));
    }
    if lib.is_null() {
        return Err(format!(
            "libmpv could not be loaded ({}). Install the libmpv library (Debian/Ubuntu: sudo apt install libmpv2, or libmpv1 on Ubuntu 22.04; Fedora: sudo dnf install mpv-libs; Arch: mpv), or set RUSTYM_LIBMPV to the library path.",
            tried.join("; ")
        ));
    }
    // The library stays loaded for the life of the process (playback runs until exit).
    unsafe {
        Ok(Api {
            create: sym(lib, "mpv_create")?,
            initialize: sym(lib, "mpv_initialize")?,
            terminate_destroy: sym(lib, "mpv_terminate_destroy")?,
            set_property: sym(lib, "mpv_set_property")?,
            set_property_string: sym(lib, "mpv_set_property_string")?,
            get_property: sym(lib, "mpv_get_property")?,
            command: sym(lib, "mpv_command")?,
            error_string: sym(lib, "mpv_error_string")?,
        })
    }
}

fn check(api: &Api, rc: c_int) -> Result<()> {
    if rc >= 0 {
        return Ok(());
    }
    let msg = unsafe {
        let p = (api.error_string)(rc);
        if p.is_null() {
            format!("mpv error {rc}")
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    };
    Err(msg)
}

fn cstr(s: &str, what: &str) -> Result<CString> {
    CString::new(s).map_err(|_| format!("{what} contains a NUL byte"))
}

fn set_str(api: &Api, raw: *mut MpvHandle, name: &str, value: &str) -> Result<()> {
    let n = cstr(name, "property name")?;
    let v = cstr(value, "property value")?;
    check(api, unsafe { (api.set_property_string)(raw, n.as_ptr(), v.as_ptr()) })
}

fn set_raw(api: &Api, raw: *mut MpvHandle, name: &str, format: c_int, data: *mut c_void) -> Result<()> {
    let n = cstr(name, "property name")?;
    check(api, unsafe { (api.set_property)(raw, n.as_ptr(), format, data) })
}

/// Types that can be written to an mpv property: `bool`, `i64`, `f64`, `&str`, `String`.
pub trait SetProperty {
    #[doc(hidden)]
    fn set_on(self, api: &Api, raw: *mut MpvHandle, name: &str) -> Result<()>;
}

impl SetProperty for bool {
    fn set_on(self, api: &Api, raw: *mut MpvHandle, name: &str) -> Result<()> {
        let mut v: c_int = self as c_int;
        set_raw(api, raw, name, FORMAT_FLAG, &mut v as *mut c_int as *mut c_void)
    }
}

impl SetProperty for i64 {
    fn set_on(self, api: &Api, raw: *mut MpvHandle, name: &str) -> Result<()> {
        let mut v = self;
        set_raw(api, raw, name, FORMAT_INT64, &mut v as *mut i64 as *mut c_void)
    }
}

impl SetProperty for f64 {
    fn set_on(self, api: &Api, raw: *mut MpvHandle, name: &str) -> Result<()> {
        let mut v = self;
        set_raw(api, raw, name, FORMAT_DOUBLE, &mut v as *mut f64 as *mut c_void)
    }
}

impl SetProperty for &str {
    fn set_on(self, api: &Api, raw: *mut MpvHandle, name: &str) -> Result<()> {
        set_str(api, raw, name, self)
    }
}

impl SetProperty for String {
    fn set_on(self, api: &Api, raw: *mut MpvHandle, name: &str) -> Result<()> {
        set_str(api, raw, name, &self)
    }
}

/// Types that can be read from an mpv property: `bool`, `i64`, `f64`, `String`.
pub trait GetProperty: Sized {
    #[doc(hidden)]
    fn get_from(api: &Api, raw: *mut MpvHandle, name: &str) -> Result<Self>;
}

impl GetProperty for bool {
    fn get_from(api: &Api, raw: *mut MpvHandle, name: &str) -> Result<Self> {
        let n = cstr(name, "property name")?;
        let mut out: c_int = 0;
        check(api, unsafe {
            (api.get_property)(raw, n.as_ptr(), FORMAT_FLAG, &mut out as *mut c_int as *mut c_void)
        })?;
        Ok(out != 0)
    }
}

impl GetProperty for i64 {
    fn get_from(api: &Api, raw: *mut MpvHandle, name: &str) -> Result<Self> {
        let n = cstr(name, "property name")?;
        let mut out: i64 = 0;
        check(api, unsafe {
            (api.get_property)(raw, n.as_ptr(), FORMAT_INT64, &mut out as *mut i64 as *mut c_void)
        })?;
        Ok(out)
    }
}

impl GetProperty for f64 {
    fn get_from(api: &Api, raw: *mut MpvHandle, name: &str) -> Result<Self> {
        let n = cstr(name, "property name")?;
        let mut out: f64 = 0.0;
        check(api, unsafe {
            (api.get_property)(raw, n.as_ptr(), FORMAT_DOUBLE, &mut out as *mut f64 as *mut c_void)
        })?;
        Ok(out)
    }
}

/// Builds an [`Mpv`] instance. Property calls before `build` set startup options.
pub struct Builder {
    raw: *mut MpvHandle,
    api: &'static Api,
}

impl Builder {
    /// Sets a startup option. On failure the handle is destroyed.
    pub fn set_property(self, name: &str, value: impl SetProperty) -> Result<Builder> {
        match value.set_on(self.api, self.raw, name) {
            Ok(()) => Ok(self),
            Err(e) => {
                unsafe { (self.api.terminate_destroy)(self.raw) };
                Err(e)
            }
        }
    }

    /// Initializes libmpv and returns the playback handle.
    pub fn build(self) -> Result<Mpv> {
        match check(self.api, unsafe { (self.api.initialize)(self.raw) }) {
            Ok(()) => Ok(Mpv { raw: self.raw, api: self.api }),
            Err(e) => {
                unsafe { (self.api.terminate_destroy)(self.raw) };
                Err(e)
            }
        }
    }
}

/// An initialized libmpv instance. Safe to share between threads.
pub struct Mpv {
    raw: *mut MpvHandle,
    api: &'static Api,
}

// SAFETY: the libmpv client API is documented as thread-safe.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

impl Mpv {
    /// Loads libmpv (first call) and creates a handle for a new player.
    pub fn builder() -> Result<Builder> {
        let api = api()?;
        let raw = unsafe { (api.create)() };
        if raw.is_null() {
            return Err("mpv_create failed".to_string());
        }
        Ok(Builder { raw, api })
    }

    /// Sets a property (or sends a property change command).
    pub fn set_property(&self, name: &str, value: impl SetProperty) -> Result<()> {
        value.set_on(self.api, self.raw, name)
    }

    /// Reads a property.
    pub fn get_property<T: GetProperty>(&self, name: &str) -> Result<T> {
        T::get_from(self.api, self.raw, name)
    }

    /// Runs an mpv command, e.g. `&["loadfile", url, "replace"]`.
    pub fn command<S: AsRef<str>>(&self, args: &[S]) -> Result<()> {
        let mut owned: Vec<CString> = Vec::with_capacity(args.len());
        for a in args {
            owned.push(cstr(a.as_ref(), "command argument")?);
        }
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        check(self.api, unsafe { (self.api.command)(self.raw, ptrs.as_mut_ptr()) })
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe { (self.api.terminate_destroy)(self.raw) };
    }
}
