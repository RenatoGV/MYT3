use std::{
    env,
    ffi::OsString,
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn download_audio(video_url: &str) -> Result<PathBuf, String> {
    let ytdlp = locate_tool("yt-dlp.exe")
        .ok_or_else(|| "No encontré yt-dlp.exe. Ponlo en la carpeta tools junto a la app.".to_string())?;
    let deno = locate_tool("deno.exe")
        .ok_or_else(|| "No encontré deno.exe. Ponlo en la carpeta tools junto a la app.".to_string())?;

    let job_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "No pude crear una carpeta temporal para la descarga.".to_string())?
        .as_millis();
    let job_dir = env::temp_dir()
        .join("myt3-downloader")
        .join(format!("audio-{job_id}"));
    fs::create_dir_all(&job_dir)
        .map_err(|_| "No pude crear una carpeta temporal para el audio.".to_string())?;

    let output_template = job_dir.join("%(id)s.%(ext)s");
    let output = Command::new(&ytdlp)
        .args([
            OsString::from("--ignore-config"),
            OsString::from("--no-playlist"),
            OsString::from("--no-progress"),
            OsString::from("--no-warnings"),
            OsString::from("--format"),
            OsString::from("bestaudio/best"),
            OsString::from("--js-runtimes"),
            OsString::from(format!("deno:{}", deno.display())),
            OsString::from("--output"),
            output_template.into_os_string(),
            OsString::from("--print"),
            OsString::from("after_move:filepath"),
            OsString::from(video_url),
        ])
        .current_dir(&job_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| "No pude iniciar yt-dlp.exe.".to_string())?;

    if !output.status.success() {
        let _ = fs::remove_dir_all(&job_dir);
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(simplify_error(&detail));
    }

    let printed_path = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .last()
        .map(str::trim)
        .map(PathBuf::from);

    let Some(path) = printed_path.filter(|path| path.is_file()) else {
        let _ = fs::remove_dir_all(&job_dir);
        return Err("yt-dlp terminó, pero no encontré el archivo de audio descargado.".into());
    };

    Ok(path)
}

fn locate_tool(name: &str) -> Option<PathBuf> {
    let executable = env::current_exe().ok()?;
    for directory in executable.ancestors().take(5) {
        let bundled = directory.join("tools").join(name);
        if bundled.is_file() {
            return Some(bundled);
        }
    }

    env::split_paths(&env::var_os("PATH")?)
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
}

fn simplify_error(stderr: &str) -> String {
    let text = stderr.to_lowercase();
    if text.contains("private video") || text.contains("video unavailable") {
        "El video no está disponible públicamente para descargar.".into()
    } else if text.contains("sign in") || text.contains("login required") {
        "YouTube exige iniciar sesión para acceder a este video; esta app no usa credenciales.".into()
    } else if text.contains("js runtime") || text.contains("javascript challenge") {
        "yt-dlp no pudo resolver el desafío de YouTube. Revisa que yt-dlp y Deno estén actualizados.".into()
    } else if text.contains("429") || text.contains("too many requests") {
        "YouTube limitó temporalmente las solicitudes. Espera un momento e inténtalo otra vez.".into()
    } else {
        "No pude descargar el audio. Comprueba la conexión y que yt-dlp esté actualizado.".into()
    }
}

