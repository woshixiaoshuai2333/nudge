//! 定时检查：借用 Windows 自带的任务计划（schtasks），登记一条「到点跑 nudge.exe --check」的任务。
//!
//! 不常驻、不占内存：到点由系统把催更以 `--check` 模式拉起来（窗口不显示），查完弹通知就退出。
//! 没按时开机也不怕：任务里写了 `StartWhenAvailable`（错过了开机后补跑）。
//!
//! 注意：写任务计划需要管理员权限（这台机器上普通权限试过是「拒绝访问」）。
//! 所以先按普通身份试；被拒了就用 `runas` 弹一次 UAC，让用户点「是」。

use crate::settings::Settings;
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const TASK_NAME: &str = "Nudge 定时检查";

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn weekday_cn(code: &str) -> &'static str {
    match code {
        "MON" => "周一",
        "TUE" => "周二",
        "WED" => "周三",
        "THU" => "周四",
        "FRI" => "周五",
        "SAT" => "周六",
        "SUN" => "周日",
        _ => "周一",
    }
}

fn weekday_xml(code: &str) -> &'static str {
    match code {
        "TUE" => "Tuesday",
        "WED" => "Wednesday",
        "THU" => "Thursday",
        "FRI" => "Friday",
        "SAT" => "Saturday",
        "SUN" => "Sunday",
        _ => "Monday",
    }
}

/// "9:5" → "09:05"；解析不了就当 09:00
pub fn norm_time(t: &str) -> String {
    let mut it = t.trim().split(':');
    let h = it
        .next()
        .and_then(|x| x.trim().parse::<u32>().ok())
        .unwrap_or(9)
        .min(23);
    let m = it
        .next()
        .and_then(|x| x.trim().parse::<u32>().ok())
        .unwrap_or(0)
        .min(59);
    format!("{h:02}:{m:02}")
}

/// 给界面 / toast 用的一句话：「每天 09:00」「每周三 09:00」「每月 15 日 09:00」
pub fn describe(s: &Settings) -> String {
    let t = norm_time(&s.schedule_time);
    match s.schedule_freq.as_str() {
        "weekly" => format!("每{} {t}", weekday_cn(&s.schedule_day)),
        "monthly" => format!(
            "每月 {} 日 {t}",
            s.schedule_day.parse::<u32>().unwrap_or(15).clamp(1, 28)
        ),
        _ => format!("每天 {t}"),
    }
}

fn trigger_xml(s: &Settings) -> String {
    let t = norm_time(&s.schedule_time);
    // 起始日期写个过去的日子就行（之后按 每天/每周/每月 重复）
    let start = format!("2025-01-01T{t}:00");
    match s.schedule_freq.as_str() {
        "weekly" => format!(
            "<CalendarTrigger><StartBoundary>{start}</StartBoundary><Enabled>true</Enabled>\
             <ScheduleByWeek><DaysOfWeek><{d} /></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek></CalendarTrigger>",
            d = weekday_xml(&s.schedule_day)
        ),
        "monthly" => {
            let d: u32 = s.schedule_day.parse::<u32>().unwrap_or(15).clamp(1, 28);
            format!(
                "<CalendarTrigger><StartBoundary>{start}</StartBoundary><Enabled>true</Enabled>\
                 <ScheduleByMonth><DaysOfMonth><Day>{d}</Day></DaysOfMonth>\
                 <Months><January /><February /><March /><April /><May /><June /><July /><August /><September /><October /><November /><December /></Months>\
                 </ScheduleByMonth></CalendarTrigger>"
            )
        }
        _ => format!(
            "<CalendarTrigger><StartBoundary>{start}</StartBoundary><Enabled>true</Enabled>\
             <ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay></CalendarTrigger>"
        ),
    }
}

fn task_xml(s: &Settings, exe: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\
<RegistrationInfo><Description>催更 · Nudge 定时检查更新（到点悄悄查一遍，有新版本弹通知）</Description></RegistrationInfo>\
<Triggers>{trigger}</Triggers>\
<Principals><Principal id=\"Author\"><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\
<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\
<AllowHardTerminate>true</AllowHardTerminate><StartWhenAvailable>true</StartWhenAvailable>\
<RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\
<IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>\
<AllowStartOnDemand>true</AllowStartOnDemand><Enabled>true</Enabled><Hidden>false</Hidden>\
<RunOnlyIfIdle>false</RunOnlyIfIdle><WakeToRun>false</WakeToRun>\
<ExecutionTimeLimit>PT10M</ExecutionTimeLimit><Priority>7</Priority></Settings>\
<Actions Context=\"Author\"><Exec><Command>\"{exe}\"</Command><Arguments>--check</Arguments></Exec></Actions></Task>",
        trigger = trigger_xml(s),
        exe = xml_escape(exe)
    )
}

/// 把 schtasks 输出的 OEM 编码（中文系统是 GBK）字节解成字符串
fn decode_acp(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        use windows_sys::Win32::Globalization::MultiByteToWideChar;
        let n = MultiByteToWideChar(0, 0, bytes.as_ptr(), bytes.len() as i32, std::ptr::null_mut(), 0);
        if n <= 0 {
            return String::from_utf8_lossy(bytes).to_string();
        }
        let mut w = vec![0u16; n as usize];
        MultiByteToWideChar(0, 0, bytes.as_ptr(), bytes.len() as i32, w.as_mut_ptr(), n);
        String::from_utf16_lossy(&w)
    }
}

/// 普通身份跑一次 schtasks（不弹窗）；成功返回输出，失败返回解码后的报错
fn run(args: &[&str]) -> Result<String, String> {
    let out = Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("跑 schtasks 失败：{e}"))?;
    let text = format!("{}\n{}", decode_acp(&out.stdout), decode_acp(&out.stderr));
    if out.status.success() {
        Ok(text)
    } else {
        Err(text.trim().to_string())
    }
}

fn is_denied(msg: &str) -> bool {
    msg.contains("拒绝访问") || msg.to_lowercase().contains("access is denied")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 以管理员身份（弹 UAC）跑一条 schtasks 命令行，等它结束并返回退出码
fn run_elevated(args_line: &str) -> Result<i32, String> {
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
    const SEE_MASK_FLAG_NO_UI: u32 = 0x0000_0400;

    let op = wide("runas");
    let file = wide("schtasks.exe");
    let params = wide(args_line);

    unsafe {
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
        sei.lpVerb = op.as_ptr();
        sei.lpFile = file.as_ptr();
        sei.lpParameters = params.as_ptr();
        sei.nShow = 0; // SW_HIDE

        if ShellExecuteExW(&mut sei) == 0 {
            return Err("需要管理员确认：UAC 弹窗被取消了（想开定时检查得点「是」）".into());
        }
        if sei.hProcess.is_null() {
            return Err("提权后的 schtasks 没启动起来".into());
        }
        WaitForSingleObject(sei.hProcess, 120_000);
        let mut code: u32 = 1;
        let _ = GetExitCodeProcess(sei.hProcess, &mut code);
        Ok(code as i32)
    }
}

/// 建 / 覆盖任务计划：到点跑 `nudge.exe --check`。普通身份被拒就用 UAC 提一次权。
pub fn apply(s: &Settings) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("拿不到自身路径：{e}"))?;
    let exe = exe.to_string_lossy().to_string();
    let xml = task_xml(s, &exe);

    // schtasks /XML 要 UTF-16（带 BOM）
    let dir = crate::sources::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("schedule_task.xml");
    let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&path, bytes).map_err(|e| format!("写任务文件失败：{e}"))?;
    let path_s = path.to_string_lossy().to_string();

    let direct = run(&["/Create", "/TN", TASK_NAME, "/XML", &path_s, "/F"]);
    match direct {
        Ok(_) => Ok(describe(s)),
        Err(e) if is_denied(&e) => {
            // 普通权限不够 → 弹一次 UAC 让管理员来干
            let line = format!("/Create /TN \"{TASK_NAME}\" /XML \"{path_s}\" /F");
            let code = run_elevated(&line)?;
            if code == 0 {
                Ok(describe(s))
            } else {
                Err(format!("登记任务计划失败（提权后退出码 {code}）"))
            }
        }
        Err(e) => Err(format!("登记任务计划失败：{e}")),
    }
}

/// 删掉任务计划（本来就没有这条任务也算成功）。要权限时同样弹 UAC。
pub fn clear() -> Result<(), String> {
    match run(&["/Delete", "/TN", TASK_NAME, "/F"]) {
        Ok(_) => Ok(()),
        Err(e) if is_denied(&e) => {
            let line = format!("/Delete /TN \"{TASK_NAME}\" /F");
            let code = run_elevated(&line)?;
            if code == 0 {
                Ok(())
            } else {
                Err(format!("删任务计划失败（提权后退出码 {code}）"))
            }
        }
        Err(e) => {
            if e.contains("找不到") || e.to_lowercase().contains("cannot find") || e.contains("不存在") {
                Ok(())
            } else {
                Err(format!("删任务计划失败：{e}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_expected_trigger_xml() {
        let mut s = Settings::default();
        s.schedule_time = "8:5".into();
        assert_eq!(norm_time(&s.schedule_time), "08:05");

        let x = task_xml(&s, r"C:\Program Files\Nudge\nudge.exe");
        assert!(x.contains("<DaysInterval>1</DaysInterval>"));
        assert!(x.contains("<StartBoundary>2025-01-01T08:05:00</StartBoundary>"));
        assert!(x.contains("--check"));
        assert!(x.contains("<StartWhenAvailable>true</StartWhenAvailable>"));
        assert!(x.contains("C:\\Program Files\\Nudge\\nudge.exe"));

        s.schedule_freq = "weekly".into();
        s.schedule_day = "WED".into();
        assert!(task_xml(&s, "x").contains("<Wednesday />"));
        assert_eq!(describe(&s), "每周三 08:05");

        s.schedule_freq = "monthly".into();
        s.schedule_day = "15".into();
        let x = task_xml(&s, "x");
        assert!(x.contains("<Day>15</Day>"));
        assert!(x.contains("<December />"));
        assert_eq!(describe(&s), "每月 15 日 08:05");
    }
}