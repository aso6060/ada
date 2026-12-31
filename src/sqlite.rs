//! Windows'un kendi SQLite'ı (winsqlite3.dll) üzerinden salt okunur sorgu.

use std::ffi::{c_char, c_int, c_void, CString};

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "C" {
    fn sqlite3_open_v2(name: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_errmsg(db: *mut c_void) -> *const c_char;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, n: c_int, st: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(st: *mut c_void) -> c_int;
    fn sqlite3_finalize(st: *mut c_void) -> c_int;
    fn sqlite3_column_int64(st: *mut c_void, i: c_int) -> i64;
    fn sqlite3_column_blob(st: *mut c_void, i: c_int) -> *const c_void;
    fn sqlite3_column_bytes(st: *mut c_void, i: c_int) -> c_int;
}

const OK: c_int = 0;
const ROW: c_int = 100;
const DONE: c_int = 101;
const READWRITE: c_int = 2;

struct Db(*mut c_void);

impl Drop for Db {
    fn drop(&mut self) {
        unsafe {
            sqlite3_close(self.0);
        }
    }
}

impl Db {
    fn err(&self) -> String {
        unsafe {
            let p = sqlite3_errmsg(self.0);
            if p.is_null() { "SQLite hatası".into() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }
        }
    }
}

struct Stmt(*mut c_void);

impl Drop for Stmt {
    fn drop(&mut self) {
        unsafe {
            sqlite3_finalize(self.0);
        }
    }
}

pub struct Row<'a>(&'a Stmt);

impl Row<'_> {
    pub fn int(&self, i: i32) -> i64 {
        unsafe { sqlite3_column_int64(self.0 .0, i) }
    }

    pub fn bytes(&self, i: i32) -> Vec<u8> {
        unsafe {
            let p = sqlite3_column_blob(self.0 .0, i) as *const u8;
            let n = sqlite3_column_bytes(self.0 .0, i);
            if p.is_null() || n <= 0 { Vec::new() } else { std::slice::from_raw_parts(p, n as usize).to_vec() }
        }
    }

    pub fn text(&self, i: i32) -> String {
        String::from_utf8_lossy(&self.bytes(i)).into_owned()
    }
}

pub fn query(path: &std::path::Path, sql: &str, mut each: impl FnMut(Row)) -> Result<(), String> {
    let name = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    let sql = CString::new(sql).map_err(|e| e.to_string())?;
    unsafe {
        let mut raw = std::ptr::null_mut();
        let rc = sqlite3_open_v2(name.as_ptr(), &mut raw, READWRITE, std::ptr::null());
        let db = Db(raw);
        if rc != OK {
            return Err(db.err());
        }
        let mut st = std::ptr::null_mut();
        if sqlite3_prepare_v2(db.0, sql.as_ptr(), -1, &mut st, std::ptr::null_mut()) != OK {
            return Err(db.err());
        }
        let st = Stmt(st);
        loop {
            match sqlite3_step(st.0) {
                ROW => each(Row(&st)),
                DONE => return Ok(()),
                _ => return Err(db.err()),
            }
        }
    }
}
