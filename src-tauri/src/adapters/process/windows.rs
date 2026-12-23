//! 用 Job Object 管理进程树。
//!
//! 进程以挂起方式创建，加入 Job 之后才开始执行，因此它之后创建的进程也都在 Job 里。Job
//! 句柄只由 DevDock 持有并且不可继承。DevDock 无论怎样退出，系统都会关闭句柄并结束全部成员。

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::mem::{offset_of, size_of, size_of_val};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, HANDLE, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::Console::{
    AttachConsole, CTRL_BREAK_EVENT, FreeConsole, GenerateConsoleCtrlEvent, GetConsoleProcessList,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenProcess, OpenThread,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    ResumeThread, THREAD_SUSPEND_RESUME,
};
use windows::core::{PCWSTR, PWSTR};

use super::{Launch, LaunchError, Launched, ProcessSupervisor, ProcessTree};
use crate::domain::run::Listener;

/// 由 DevDock 强制结束的进程使用的退出码。
const KILLED: u32 = 1;

pub struct System;

impl ProcessSupervisor for System {
    fn launch(&self, launch: &Launch<'_>) -> Result<Launched, LaunchError> {
        let job = Job::new().map_err(LaunchError::Manage)?;
        // 自己有控制台时让子进程共用它，否则给子进程一个看不见的控制台。
        let mut flags = CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP;
        if !has_console() {
            flags |= CREATE_NO_WINDOW;
        }
        let mut root = Command::new(launch.program)
            .args(launch.args)
            .current_dir(launch.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(flags.0)
            .spawn()
            .map_err(LaunchError::Create)?;
        if let Err(error) = job.adopt(&root).and_then(|()| resume(&root)) {
            let _ = root.kill();
            let _ = root.wait();
            return Err(LaunchError::Manage(error));
        }
        let stdout = root.stdout.take().expect("已设置管道");
        let stderr = root.stderr.take().expect("已设置管道");
        Ok(Launched {
            tree: Arc::new(Tree {
                job,
                id: root.id(),
                root: Mutex::new(root),
            }),
            stdout: Box::new(stdout),
            stderr: Box::new(stderr),
        })
    }

    fn listeners(&self, port: u16) -> io::Result<Vec<Listener>> {
        let mut found = Vec::new();
        let v4 = tcp_table(AF_INET.0.into())?;
        for row in rows::<MIB_TCPROW_OWNER_PID>(&v4, offset_of!(MIB_TCPTABLE_OWNER_PID, table)) {
            if network_port(row.dwLocalPort) == port {
                found.push(Listener {
                    address: Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).into(),
                    pid: Some(row.dwOwningPid),
                });
            }
        }
        let v6 = tcp_table(AF_INET6.0.into())?;
        for row in rows::<MIB_TCP6ROW_OWNER_PID>(&v6, offset_of!(MIB_TCP6TABLE_OWNER_PID, table)) {
            if network_port(row.dwLocalPort) == port {
                found.push(Listener {
                    address: IpAddr::from(Ipv6Addr::from(row.ucLocalAddr)).to_canonical(),
                    pid: Some(row.dwOwningPid),
                });
            }
        }
        Ok(found)
    }

    fn program_name(&self, pid: u32) -> Option<String> {
        // SAFETY: 句柄有效并立即交给 `OwnedHandle` 管理。
        let process = unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            OwnedHandle::from_raw_handle(handle.0)
        };
        let mut buffer = [0_u16; 1024];
        let mut length = buffer.len() as u32;
        // SAFETY: `length` 是缓冲区能容纳的字符数，返回后为实际写入的字符数。
        unsafe {
            QueryFullProcessImageNameW(
                HANDLE(process.as_raw_handle()),
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &raw mut length,
            )
            .ok()?;
        }
        let path = PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]));
        Some(path.file_name()?.to_string_lossy().into_owned())
    }
}

struct Tree {
    job: Job,
    /// 根进程的编号。它的句柄保存在 `root` 里，丢弃之前编号不会被重用。
    id: u32,
    root: Mutex<Child>,
}

impl ProcessTree for Tree {
    fn wait(&self) -> io::Result<Option<i32>> {
        Ok(self.root.lock().unwrap().wait()?.code())
    }

    fn interrupt(&self) -> bool {
        // 每个进程只能连着一个控制台，所以逐个处理。
        static TURN: Mutex<()> = Mutex::new(());
        let _turn = TURN.lock().unwrap();
        // SAFETY: 这些调用不涉及内存。Ctrl+Break 只发给以根进程编号命名的进程组，DevDock
        // 不在其中。
        unsafe {
            if has_console() {
                return GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, self.id).is_ok();
            }
            // 图形程序没有控制台，进程已经结束时也连接不上。
            if AttachConsole(self.id).is_err() {
                return false;
            }
            let sent = GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, self.id).is_ok();
            let _ = FreeConsole();
            sent
        }
    }

    fn kill(&self) -> io::Result<()> {
        // SAFETY: Job 句柄在 `self` 存活期间有效。
        Ok(unsafe { TerminateJobObject(self.job.handle(), KILLED) }?)
    }

    fn members(&self) -> io::Result<Vec<u32>> {
        self.job.members()
    }
}

/// 句柄关闭时，系统结束全部成员。
struct Job(OwnedHandle);

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: 不命名、使用默认安全属性，因此句柄不可继承。返回的句柄归我们所有。
        let job = unsafe {
            let handle = CreateJobObjectW(None, PCWSTR::null())?;
            Self(OwnedHandle::from_raw_handle(handle.0))
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // 后一项让崩溃的程序直接退出，不弹出系统的错误窗口。
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        // SAFETY: 指针和长度描述的是同一个结构。
        unsafe {
            SetInformationJobObject(
                job.handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                size_of_val(&limits) as u32,
            )?;
        }
        Ok(job)
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    fn adopt(&self, child: &Child) -> io::Result<()> {
        // SAFETY: 两个句柄都有效。
        Ok(unsafe { AssignProcessToJobObject(self.handle(), HANDLE(child.as_raw_handle())) }?)
    }

    fn members(&self) -> io::Result<Vec<u32>> {
        let header = offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
        let mut capacity = 64;
        loop {
            // 以 usize 为单位分配，保证对齐。
            let mut buffer = vec![0_usize; header.div_ceil(size_of::<usize>()) + capacity];
            // SAFETY: 缓冲区可写，长度以字节计。
            let result = unsafe {
                QueryInformationJobObject(
                    Some(self.handle()),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast::<c_void>(),
                    size_of_val(&buffer[..]) as u32,
                    None,
                )
            };
            match result {
                Ok(()) => {
                    // SAFETY: 系统写入了头部，编号的数量不超过缓冲区能容纳的数量。
                    let ids = unsafe {
                        let list = buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
                        let count = (*list).NumberOfProcessIdsInList as usize;
                        let first = (&raw const (*list).ProcessIdList).cast::<usize>();
                        std::slice::from_raw_parts(first, count.min(capacity))
                    };
                    return Ok(ids.iter().map(|id| *id as u32).collect());
                }
                Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => capacity *= 2,
                Err(error) => return Err(error.into()),
            }
        }
    }
}

/// 让挂起创建的进程开始执行。标准库不提供主线程句柄，所以从系统快照里找到它。
fn resume(child: &Child) -> io::Result<()> {
    // SAFETY: 快照句柄和线程句柄都立即交给 `OwnedHandle`，结构的长度字段按要求填写。
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?;
        let _snapshot = OwnedHandle::from_raw_handle(snapshot.0);
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..THREADENTRY32::default()
        };
        let mut resumed = false;
        let mut next = Thread32First(snapshot, &raw mut entry);
        while next.is_ok() {
            if entry.th32OwnerProcessID == child.id() {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID)?;
                let _thread = OwnedHandle::from_raw_handle(thread.0);
                if ResumeThread(thread) == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                resumed = true;
            }
            next = Thread32Next(snapshot, &raw mut entry);
        }
        if resumed {
            Ok(())
        } else {
            Err(io::Error::other("找不到进程的主线程"))
        }
    }
}

/// DevDock 自己有没有控制台。
///
/// 停止任务时会短暂连上任务的控制台，那时再问就会答错，所以只在启动第一个任务时判断一次。
fn has_console() -> bool {
    static OWN: LazyLock<bool> = LazyLock::new(|| {
        // SAFETY: 切片由绑定转换成指针和长度。返回 0 表示没有连接控制台。
        unsafe { GetConsoleProcessList(&mut [0]) != 0 }
    });
    *OWN
}

/// 读取处于监听状态的 TCP 表，返回系统写入的原始内容。
fn tcp_table(family: u32) -> io::Result<Vec<u32>> {
    let mut size = 0_u32;
    let mut buffer: Vec<u32> = Vec::new();
    // 表可能在两次调用之间变大，因此多试几次。
    for _ in 0..8 {
        let target = (!buffer.is_empty()).then(|| buffer.as_mut_ptr().cast::<c_void>());
        // SAFETY: `size` 与缓冲区的字节数一致。缓冲区不够大时系统只写回需要的长度。
        let code = unsafe {
            GetExtendedTcpTable(
                target,
                &raw mut size,
                false,
                family,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if code == ERROR_INSUFFICIENT_BUFFER.0 {
            buffer = vec![0; (size as usize).div_ceil(size_of::<u32>()) + 256];
            size = size_of_val(&buffer[..]) as u32;
        } else if code == NO_ERROR.0 {
            return Ok(buffer);
        } else {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
    }
    Err(io::Error::other("端口列表变化太快，没有读到完整内容"))
}

/// 表的开头是行数，从 `offset` 开始是各行。
fn rows<T>(table: &[u32], offset: usize) -> &[T] {
    let Some(count) = table.first() else {
        return &[];
    };
    let room = (size_of_val(table) - offset) / size_of::<T>();
    // SAFETY: 行只含 32 位整数和字节，对齐不超过 4。数量受缓冲区大小限制。
    unsafe {
        let first = table.as_ptr().byte_add(offset).cast::<T>();
        std::slice::from_raw_parts(first, (*count as usize).min(room))
    }
}

/// 端口按网络字节序放在低 16 位。
fn network_port(value: u32) -> u16 {
    u16::from_be(value as u16)
}
