use super::*;
use serde::Serialize;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct ConverterStatus {
    pub(crate) available: bool,
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) version: String,
}

pub(crate) fn converter_target(ext: &str) -> Option<&'static str> {
    match ext {
        "doc" => Some("docx"),
        "ppt" => Some("pptx"),
        _ => None,
    }
}

pub(crate) fn find_converter() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("KGN_SOFFICE") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let names: &[&str] = if cfg!(windows) {
        &["soffice.exe", "soffice.com", "libreoffice.exe"]
    } else {
        &["soffice", "libreoffice"]
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    if cfg!(windows) {
        for key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(root) = std::env::var_os(key) {
                dirs.push(PathBuf::from(root).join("LibreOffice").join("program"));
            }
        }
    }
    for dir in dirs {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn run_command(cmd: &mut Command, timeout: Duration, capture: bool) -> Result<(Option<i32>, String), String> {
    cmd.stdin(Stdio::null())
        .stdout(if capture {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|_| "无法启动本地转换组件".to_string())?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut output = String::new();
                if capture && let Some(mut stdout) = child.stdout.take() {
                    let _ = stdout.read_to_string(&mut output);
                }
                return Ok((status.code(), output));
            }
            Ok(None) => {
                if started.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("本地转换超时".to_string());
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("本地转换进程异常：{e}")),
        }
    }
}

pub(crate) fn status_from(path: Option<PathBuf>) -> ConverterStatus {
    let Some(path) = path.filter(|path| path.is_file()) else {
        return ConverterStatus {
            available: false,
            name: String::new(),
            path: String::new(),
            version: String::new(),
        };
    };
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("soffice")
        .to_string();
    let mut probe = Command::new(&path);
    probe.arg("--version");
    let version = run_command(&mut probe, Duration::from_secs(3), true)
        .ok()
        .map(|(_, output)| output.trim().lines().next().unwrap_or("").trim().to_string())
        .filter(|line| !line.is_empty())
        .unwrap_or_default();
    ConverterStatus {
        available: true,
        name,
        path: path.to_string_lossy().to_string(),
        version,
    }
}

pub(crate) fn converter_status() -> ConverterStatus {
    status_from(find_converter())
}

pub(crate) fn convert_legacy(
    ext: &str,
    source: &Path,
    out_dir: &Path,
    converter: &Path,
) -> Res<PathBuf> {
    let target = converter_target(ext).ok_or("不支持的旧版 Office 格式")?;
    fs::create_dir_all(out_dir).map_err(err)?;
    if !converter.is_file() {
        return Err("未检测到本地转换组件，请另存为 DOCX、PPTX 或 PDF".into());
    }
    let mut cmd = Command::new(converter);
    cmd.args([
        "--headless",
        "--norestore",
        "--nolockcheck",
        "--convert-to",
        target,
        "--outdir",
    ])
    .arg(out_dir)
    .arg(source);
    let (code, _) = run_command(&mut cmd, Duration::from_secs(60), false)
        .map_err(|e| format!("旧版 Office 转换失败：{e}"))?;
    if code != Some(0) {
        return Err("旧版 Office 转换失败，请另存为 DOCX、PPTX 或 PDF".into());
    }
    let converted = fs::read_dir(out_dir)
        .map_err(err)?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| value.eq_ignore_ascii_case(target))
        })
        .ok_or("本地转换未生成有效文件，请另存为新格式")?;
    Ok(converted)
}

#[tauri::command]
pub fn office_converter_status() -> ConverterStatus {
    converter_status()
}
