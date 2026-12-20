//! ffmpeg 查找与倒放执行。
//!
//! 相比原 C# 版本，这里用 Rust `Command` 的参数数组传递方式，
//! 彻底避免了手工转义命令行参数（原版 `Quote` 函数）带来的边界问题。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 写诊断日志：仅当设置 REVERSE_AUDIO_LOG 环境变量时生效。
pub fn diag(message: &str) {
    let Ok(path) = std::env::var("REVERSE_AUDIO_LOG") else {
        return;
    };
    if path.is_empty() {
        return;
    }
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(file, "{} {}", now_hms(), message);
    }
}

fn now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let s = secs % 60;
    let m = (secs / 60) % 60;
    let h = (secs / 3600) % 24;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

/// 按优先级查找 ffmpeg：环境变量 → 程序目录 → 工作区工具目录 → PATH。
/// 已移除原版硬编码的个人机器绝对路径。
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("FFMPEG_PATH") {
        let p = PathBuf::from(&env);
        if p.is_file() {
            return Some(p);
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ffmpeg.exe"));
            candidates.push(dir.join("ffmpeg").join("bin").join("ffmpeg.exe"));

            // 向上最多 6 层查找 _tools 目录，兼容工作区布局
            let mut up = Some(dir);
            for _ in 0..6 {
                if let Some(d) = up {
                    candidates.push(
                        d.join("_tools")
                            .join("ffmpeg")
                            .join("ffmpeg-9.1-essentials_build")
                            .join("bin")
                            .join("ffmpeg.exe"),
                    );
                    candidates.push(d.join("_tools").join("ffmpeg").join("bin").join("ffmpeg.exe"));
                    up = d.parent();
                } else {
                    break;
                }
            }
        }
    }

    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir.join("ffmpeg.exe"));
            #[cfg(not(target_os = "windows"))]
            candidates.push(dir.join("ffmpeg"));
        }
    }

    candidates.into_iter().find(|p| p.is_file())
}

/// 执行一次倒放。成功返回 Ok，失败返回 ffmpeg 的错误文本。
///
/// `cancel` 用于响应窗口关闭：置位后等待中的循环会终止并 kill 子进程。
#[cfg(target_os = "windows")]
fn spawn_command(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW = 0x08000000
    cmd.creation_flags(0x08000000).spawn()
}

#[cfg(not(target_os = "windows"))]
fn spawn_command(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    cmd.spawn()
}

pub fn reverse(
    ffmpeg: &Path,
    input: &Path,
    output: &Path,
    codec_args: &[&str],
    cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;

    let mut cmd = Command::new(ffmpeg);
    cmd.arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-nostdin")
        .arg("-n")
        .arg("-i")
        .arg(input)
        .arg("-map")
        .arg("0:a:0")
        .arg("-vn")
        .arg("-af")
        .arg("areverse")
        .args(codec_args)
        .arg(output)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    diag(&format!("ffmpeg args={:?}", cmd.get_args().collect::<Vec<_>>()));

    let mut child = spawn_command(&mut cmd).map_err(|e| format!("ffmpeg 无法启动: {}", e))?;

    // 循环等待，期间响应取消请求（关闭窗口）
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if cancel.load(Ordering::SeqCst) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("已取消".to_owned());
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            Err(e) => return Err(format!("等待 ffmpeg 失败: {}", e)),
        }
    };

    let mut stderr = String::new();
    use std::io::Read;
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut stderr);
    }
    let stderr = stderr.trim().to_owned();

    diag(&format!(
        "ffmpeg exit={} output={} exists={}",
        status.code().unwrap_or(-1),
        output.display(),
        output.is_file()
    ));

    let output_ok = output.is_file()
        && std::fs::metadata(output).map(|m| m.len() > 0).unwrap_or(false);

    if status.success() && output_ok {
        Ok(())
    } else if !stderr.is_empty() {
        Err(stderr)
    } else {
        Err("音频可能已损坏，或里面没有可用的声音。".to_owned())
    }
}
