#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;

fn main() {
    unsafe {
        let mutex = CreateMutexW(None, true, w!("BloomNativeSingleInstance")).ok();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Some(h) = mutex {
                let _ = CloseHandle(h);
            }
            return;
        }

        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        if let Err(err) = bloom::ui::run() {
            eprintln!("bloom error: {err}");
        }
        if com_ok {
            CoUninitialize();
        }
        if let Some(h) = mutex {
            let _ = CloseHandle(h);
        }
    }
}
