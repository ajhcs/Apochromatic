//! What Windows is asked for.
use std::ffi::c_void;
use std::fs;
use std::mem::{size_of, size_of_val, zeroed};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::process::Child;
use std::ptr::{null, null_mut};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::StationsAndDesktops::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::{Result, said};

pub const MB: f64 = 1024.0 * 1024.0;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(wide: &[u16]) -> String {
    let end = wide.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&wide[..end.unwrap_or(wide.len())])
}

pub fn see_pixels() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// A job whose processes end when its last handle is closed.
unsafe fn job() -> HANDLE {
    unsafe {
        let job = CreateJobObjectW(null(), null());
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        let info = (&raw const limits).cast();
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, info, size);
        job
    }
}

/// Has everything that is started from here on end with this process.
#[allow(dead_code)]
pub fn end_together() -> Result<()> {
    match unsafe { AssignProcessToJobObject(job(), GetCurrentProcess()) } {
        0 => Err("could not tie what is started to this process".into()),
        _ => Ok(()),
    }
}

/// Runs this program again with `args`, on a desktop that is never shown.
/// What it starts is there as well, and ends when this process does.
pub fn on_own_desktop(args: &[String]) -> Result<()> {
    let exe = std::env::current_exe().map_err(said)?;
    let mut line = format!("\"{}\" --unseen", exe.display());
    for arg in args {
        if arg.contains('"') {
            return Err("no quotes in arguments".into());
        }
        line += &format!(" \"{}\"", arg.trim_end_matches('\\'));
    }
    let name = format!("apo-bench-{}", std::process::id());
    let (mut line, mut desktop) = (wide(&line), wide(&name));
    unsafe {
        let job = CreateJobObjectW(null(), null());
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        let info = (&raw const limits).cast();
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, info, size);

        let desk = CreateDesktopW(desktop.as_ptr(), null(), null(), 0, GENERIC_ALL, null());
        if desk.is_null() {
            return Err("no desktop".into());
        }
        let handles = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| GetStdHandle(which));
        for handle in handles {
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        }
        let mut start: STARTUPINFOW = zeroed();
        start.cb = size_of::<STARTUPINFOW>() as u32;
        start.lpDesktop = desktop.as_mut_ptr();
        start.dwFlags = STARTF_USESTDHANDLES;
        [start.hStdOutput, start.hStdError] = handles;
        let mut process: PROCESS_INFORMATION = zeroed();
        let ok = CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_SUSPENDED,
            null(),
            null(),
            &start,
            &mut process,
        );
        if ok == 0 {
            CloseDesktop(desk);
            return Err("could not start on the desktop".into());
        }
        if AssignProcessToJobObject(job, process.hProcess) == 0 {
            TerminateProcess(process.hProcess, 1);
            CloseDesktop(desk);
            return Err("could not tie the measurement to this process".into());
        }
        ResumeThread(process.hThread);
        WaitForSingleObject(process.hProcess, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process.hProcess, &mut code);
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
        CloseHandle(job);
        CloseDesktop(desk);
        match code {
            0 => Ok(()),
            _ => Err(format!("ended with {code}")),
        }
    }
}

/// A process to measure.
pub trait Process {
    fn handle(&self) -> HANDLE;
    fn number(&self) -> u32;
}

impl Process for Child {
    fn handle(&self) -> HANDLE {
        self.as_raw_handle()
    }

    fn number(&self) -> u32 {
        self.id()
    }
}

/// A process that one started here has started. Ends with this.
pub struct Fresh(HANDLE, u32);

impl Process for Fresh {
    fn handle(&self) -> HANDLE {
        self.0
    }

    fn number(&self) -> u32 {
        self.1
    }
}

impl Drop for Fresh {
    fn drop(&mut self) {
        unsafe {
            TerminateProcess(self.0, 1);
            CloseHandle(self.0);
        }
    }
}

/// All processes: number, parent, threads, name.
fn processes() -> Vec<(u32, u32, u32, String)> {
    let mut found = vec![];
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            found.push((
                entry.th32ProcessID,
                entry.th32ParentProcessID,
                entry.cntThreads,
                text(&entry.szExeFile),
            ));
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    found
}

/// The process that `parent` started and that still runs.
pub fn started_by(parent: u32) -> Option<Fresh> {
    let mut all = processes().into_iter();
    let (number, ..) = all.find(|process| process.1 == parent)?;
    let rights = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_TERMINATE;
    let handle = unsafe { OpenProcess(rights, 0, number) };
    (!handle.is_null()).then_some(Fresh(handle, number))
}

pub fn threads(number: u32) -> u32 {
    let mut all = processes().into_iter();
    let found = all.find(|process| process.0 == number);
    found.map_or(0, |process| process.2)
}

/// Whether someone compiles or links, which takes all the processors.
pub fn compiling() -> bool {
    const NAMES: [&str; 6] = [
        "rustc.exe",
        "link.exe",
        "rust-lld.exe",
        "lld-link.exe",
        "cl.exe",
        "clang.exe",
    ];
    let mut all = processes().into_iter();
    all.any(|(.., name)| NAMES.contains(&name.to_lowercase().as_str()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Window(pub HWND);

/// The app's windows. It has others, for the tray and the like.
pub fn windows_of(process: u32) -> Vec<Window> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> i32 {
        unsafe {
            let found = &mut *(found as *mut (u32, Vec<Window>));
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            let mut class = [0u16; 64];
            GetClassNameW(window, class.as_mut_ptr(), 64);
            let window = Window(window);
            let (width, height) = window.size();
            if owner == found.0 && text(&class) == "Window Class" && width.min(height) > 200 {
                found.1.push(window);
            }
        }
        1
    }
    let mut found: (u32, Vec<Window>) = (process, vec![]);
    unsafe { EnumWindows(Some(each), &raw mut found as LPARAM) };
    found.1
}

impl Window {
    /// Of what is inside its frame.
    pub fn size(self) -> (i32, i32) {
        let mut inside = RECT::default();
        unsafe { GetClientRect(self.0, &mut inside) };
        (inside.right, inside.bottom)
    }

    pub fn close(self) {
        unsafe { PostMessageW(self.0, WM_CLOSE, 0, 0) };
    }

    pub fn resize(self, size: (i32, i32)) -> (i32, i32) {
        for _ in 0..3 {
            let (now, mut outside) = (self.size(), RECT::default());
            if now == size {
                break;
            }
            unsafe {
                GetWindowRect(self.0, &mut outside);
                let width = size.0 + outside.right - outside.left - now.0;
                let height = size.1 + outside.bottom - outside.top - now.1;
                // Without asking the window, which would keep to the screen.
                let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING;
                SetWindowPos(self.0, null_mut(), 0, 0, width, height, how);
            }
            sleep(Duration::from_millis(400));
        }
        self.size()
    }

    /// Turns the wheel over the middle of the window.
    pub fn wheel(self, notches: u32, seconds: f64, delta: i16, sideways: bool) {
        let (width, height) = self.size();
        let spot = (((height / 2) << 16) | (width / 2)) as LPARAM;
        let message = if sideways {
            WM_MOUSEHWHEEL
        } else {
            WM_MOUSEWHEEL
        };
        let start = Instant::now();
        unsafe {
            PostMessageW(self.0, WM_MOUSEMOVE, 0, spot);
            for notch in 0..notches {
                let due = f64::from(notch) * seconds / f64::from(notches);
                sleep(Duration::from_secs_f64(due).saturating_sub(start.elapsed()));
                // The real pointer is elsewhere, so Windows says at once that
                // it left. The app takes input after a paint, so one queued
                // behind the wheel is ahead of that.
                let near = spot + 1 + (notch % 2) as LPARAM;
                PostMessageW(self.0, WM_MOUSEMOVE, 0, near);
                PostMessageW(self.0, message, (delta as u16 as usize) << 16, spot);
                PostMessageW(self.0, WM_PAINT, 0, 0);
            }
        }
    }

    /// What the window shows, from the top: width, height and BGRA.
    pub fn pixels(self) -> Result<(i32, i32, Vec<u8>)> {
        let (width, height) = self.size();
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let shown = unsafe {
            let screen = GetDC(self.0);
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(memory, bitmap);
            // The inside alone, with what the GPU drew.
            let shown = PrintWindow(self.0, memory, (1 | 2) as PRINT_WINDOW_FLAGS);
            SelectObject(memory, old);
            let into = pixels.as_mut_ptr().cast();
            let lines = height as u32;
            let rows = GetDIBits(memory, bitmap, 0, lines, into, &mut info, DIB_RGB_COLORS);
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(self.0, screen);
            shown != 0 && rows == height
        };
        if !shown {
            return Err("no picture of the window".into());
        }
        Ok((width, height, pixels))
    }

    /// Writes what the window shows as a BMP.
    pub fn shot(self, path: &Path) -> Result<()> {
        let (width, height, pixels) = self.pixels()?;
        let mut file = Vec::with_capacity(54 + pixels.len());
        file.extend(b"BM");
        file.extend((54 + pixels.len() as u32).to_le_bytes());
        file.extend(0u32.to_le_bytes());
        file.extend(54u32.to_le_bytes());
        for value in [40, width, -height, 1 | (32 << 16), 0, 0, 0, 0, 0, 0] {
            file.extend(value.to_le_bytes());
        }
        file.extend(pixels);
        fs::write(path, file).map_err(said)
    }
}

pub fn keep_to(child: &Child, processors: usize) -> Result<()> {
    match unsafe { SetProcessAffinityMask(child.as_raw_handle(), processors) } {
        0 => Err("no such processors".into()),
        _ => Ok(()),
    }
}

pub struct Usage {
    pub cpu_ms: f64,
    /// What Task Manager lists as Memory.
    pub private_ws_mb: f64,
    pub ws_mb: f64,
    pub peak_ws_mb: f64,
    pub commit_mb: f64,
}

pub fn usage(process: &impl Process) -> Result<Usage> {
    let handle = process.handle();
    let mut times = [FILETIME::default(); 4];
    let [made, ended, kernel, user] = &mut times;
    let mut memory = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        K32GetProcessMemoryInfo(handle, (&raw mut memory).cast(), memory.cb) != 0
            && GetProcessTimes(handle, made, ended, kernel, user) != 0
    };
    if !ok {
        return Err("the process ended".into());
    }
    let ms = |time: &FILETIME| {
        ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) as f64 / 1e4
    };
    let mb = |bytes: usize| bytes as f64 / MB;
    Ok(Usage {
        cpu_ms: ms(kernel) + ms(user),
        private_ws_mb: mb(memory.PrivateWorkingSetSize),
        ws_mb: mb(memory.WorkingSetSize),
        peak_ws_mb: mb(memory.PeakWorkingSetSize),
        commit_mb: mb(memory.PrivateUsage),
    })
}

/// Pages next to each other with the same rights.
pub struct Region {
    pub allocation: usize,
    /// Bytes that are in memory and only this process's.
    pub own: usize,
    pub guard: bool,
}

pub fn regions(process: &impl Process) -> Vec<Region> {
    const PAGE: usize = 4096;
    let (handle, mut at, mut found) = (process.handle(), 0usize, vec![]);
    let mut region = MEMORY_BASIC_INFORMATION::default();
    let size = size_of_val(&region);
    while unsafe { VirtualQueryEx(handle, at as *const c_void, &mut region, size) } != 0 {
        let base = region.BaseAddress as usize;
        at = base + region.RegionSize;
        if region.State != MEM_COMMIT {
            continue;
        }
        let mut own = 0;
        for first in (base..at).step_by(PAGE << 16) {
            let end = at.min(first + (PAGE << 16));
            // An address, and room for what is known about its page.
            let mut pages: Vec<[usize; 2]> =
                (first..end).step_by(PAGE).map(|page| [page, 0]).collect();
            let size = size_of_val(pages.as_slice()) as u32;
            unsafe { K32QueryWorkingSetEx(handle, pages.as_mut_ptr().cast(), size) };
            // In memory, and not shared.
            let private = |page: &&[usize; 2]| page[1] & 1 != 0 && (page[1] >> 15) & 1 == 0;
            own += PAGE * pages.iter().filter(private).count();
        }
        found.push(Region {
            allocation: region.AllocationBase as usize,
            own,
            guard: region.Protect & PAGE_GUARD != 0,
        });
    }
    found
}

/// The name of the file that is mapped at an address.
pub fn file_at(process: &impl Process, at: usize) -> Option<String> {
    let mut name = [0u16; 1024];
    let at = at as *const c_void;
    let length = unsafe { K32GetMappedFileNameW(process.handle(), at, name.as_mut_ptr(), 1024) };
    let name = text(&name);
    (length > 0).then(|| name.rsplit('\\').next().unwrap_or(&name).to_owned())
}

/// Which heap an allocation is a segment of, if it is one.
pub fn heap_at(process: &impl Process, at: usize) -> Option<usize> {
    let mut head = [0u32; 12];
    let (size, into) = (size_of_val(&head), head.as_mut_ptr().cast());
    let at = at as *const c_void;
    let ok = unsafe { ReadProcessMemory(process.handle(), at, into, size, null_mut()) };
    let heap = head[10] as usize | ((head[11] as usize) << 32);
    (ok != 0 && head[4] == 0xFFEE_FFEE).then_some(heap)
}
