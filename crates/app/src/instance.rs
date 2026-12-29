//! Windows 单实例互斥锁与二次启动唤醒。
//!
//! 防止重复双击打开多个 RustLeague 进程、任务栏出现多个图标且互相竞争同一份 LCU 连接；
//! 当主实例正缩在系统托盘时，再次启动程序会通过命名事件立刻唤醒已有实例，不产生第二个进程。

#[cfg(target_os = "windows")]
mod imp {
    use windows::{
        Win32::{
            Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
            System::Threading::{
                CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
            },
        },
        core::w,
    };

    const MUTEX_NAME: windows::core::PCWSTR = w!("Local\\RustLeague_SingleInstance_v1");
    const WAKE_NAME: windows::core::PCWSTR = w!("Local\\RustLeague_Wake_v1");

    pub struct SingleInstance {
        mutex: HANDLE,
        wake: HANDLE,
    }

    // Win32 HANDLE 可安全跨线程传递并在退出时关闭
    unsafe impl Send for SingleInstance {}

    impl SingleInstance {
        pub fn acquire() -> Option<Self> {
            unsafe {
                let Ok(mutex) = CreateMutexW(None, false, MUTEX_NAME) else { return Some(Self::empty()) };
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    // 唤醒已有实例（即便它目前缩在系统托盘没有可见窗口）
                    if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, WAKE_NAME) {
                        let _ = SetEvent(ev);
                        let _ = CloseHandle(ev);
                    }
                    let _ = CloseHandle(mutex);
                    return None;
                }
                let wake = CreateEventW(None, false, false, WAKE_NAME).unwrap_or_default();
                Some(Self { mutex, wake })
            }
        }

        fn empty() -> Self {
            Self { mutex: HANDLE::default(), wake: HANDLE::default() }
        }

        /// 在后台零占用等待二次启动唤醒信号。
        pub fn on_wake(&self, tx: async_channel::Sender<()>) {
            if self.wake.is_invalid() {
                return;
            }
            let raw = self.wake.0 as usize;
            let _ = std::thread::Builder::new().name("single-instance-wake".into()).spawn(move || {
                let handle = HANDLE(raw as *mut _);
                loop {
                    let wait = unsafe { WaitForSingleObject(handle, INFINITE) };
                    if wait.0 != 0 || tx.try_send(()).is_err() {
                        break;
                    }
                }
            });
        }
    }

    impl Drop for SingleInstance {
        fn drop(&mut self) {
            unsafe {
                if !self.wake.is_invalid() {
                    let _ = CloseHandle(self.wake);
                }
                if !self.mutex.is_invalid() {
                    let _ = CloseHandle(self.mutex);
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub struct SingleInstance;

    impl SingleInstance {
        pub fn acquire() -> Option<Self> {
            Some(Self)
        }

        pub fn on_wake(&self, _tx: async_channel::Sender<()>) {}
    }
}

pub use imp::SingleInstance;
