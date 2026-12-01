//! Operaciones externas de audio. FFmpeg y FFprobe se buscan junto a la app o en PATH.
use std::{env, io::Read, path::{Path, PathBuf}, process::{Command, Stdio}};

pub fn probe_duration(path: &Path) -> Result<f64, String> {
    let ffprobe = locate_tool("ffprobe.exe").ok_or_else(|| "Falta ffprobe.exe. Coloca las herramientas portables de FFmpeg en la carpeta tools junto a la app.".to_string())?;
    let result = Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "default=noprint_wrappers=1:nokey=1"])
        .arg(path).stdout(Stdio::piped()).stderr(Stdio::null()).output()
        .map_err(|_| "No pude iniciar ffprobe.exe.".to_string())?;
    if !result.status.success() { return Err("FFprobe no pudo leer la duración del audio.".into()); }
    String::from_utf8_lossy(&result.stdout).trim().parse::<f64>()
        .map_err(|_| "FFprobe no devolvió una duración válida.".into())
}

/// Decodifica la pista en mono a 8 kHz y conserva solo 256 picos de amplitud.
/// La RAM usada no crece con la duración del audio.
pub fn analyze_waveform(path: &Path, duration_seconds: f64) -> Result<Vec<f32>, String> {
    let ffmpeg = locate_tool("ffmpeg.exe").ok_or_else(|| "Falta ffmpeg.exe para analizar la forma de onda.".to_string())?;
    let mut child = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-vn", "-i"])
        .arg(path)
        .args(["-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1"])
        .stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|_| "No pude iniciar FFmpeg para analizar el audio.".to_string())?;
    let mut stdout = child.stdout.take().ok_or_else(|| "FFmpeg no abrió la salida de audio.".to_string())?;
    let bucket_samples = ((duration_seconds.max(1.0) * 8000.0) / 256.0).ceil() as usize;
    let mut peaks = Vec::with_capacity(256);
    let mut buffer = [0u8; 8192];
    let mut pending_byte = None;
    let mut bucket_peak = 0.0f32;
    let mut bucket_count = 0usize;
    loop {
        let read = stdout.read(&mut buffer).map_err(|_| "No pude leer el audio decodificado por FFmpeg.".to_string())?;
        if read == 0 { break; }
        let mut start = 0;
        if let Some(previous) = pending_byte.take() {
            let sample = i16::from_le_bytes([previous, buffer[0]]) as f32;
            bucket_peak = bucket_peak.max(sample.abs() / i16::MAX as f32);
            bucket_count += 1;
            start = 1;
        }
        let usable = start + ((read - start) / 2) * 2;
        for sample_bytes in buffer[start..usable].chunks_exact(2) {
            let sample = i16::from_le_bytes([sample_bytes[0], sample_bytes[1]]) as f32;
            bucket_peak = bucket_peak.max(sample.abs() / i16::MAX as f32);
            bucket_count += 1;
            if bucket_count >= bucket_samples {
                if peaks.len() < 512 { peaks.push(bucket_peak.min(1.0)); }
                else if let Some(last) = peaks.last_mut() { *last = last.max(bucket_peak.min(1.0)); }
                bucket_peak = 0.0;
                bucket_count = 0;
            }
        }
        if usable < read { pending_byte = Some(buffer[read - 1]); }
    }
    if bucket_count > 0 {
        if peaks.len() < 512 { peaks.push(bucket_peak.min(1.0)); }
        else if let Some(last) = peaks.last_mut() { *last = last.max(bucket_peak.min(1.0)); }
    }
    let status = child.wait().map_err(|_| "No pude cerrar el proceso de análisis de FFmpeg.".to_string())?;
    if !status.success() || peaks.is_empty() { return Err("FFmpeg no pudo analizar esta pista de audio.".into()); }
    Ok(peaks)
}

pub fn export_mp3(source: &Path, destination: &Path, start: f64, end: f64, cut: Option<(f64, f64)>, silence_at: f64, silence_seconds: f64, bitrate: u16) -> Result<(), String> {
    let ffmpeg = locate_tool("ffmpeg.exe").ok_or_else(|| "Falta ffmpeg.exe. Coloca las herramientas portables de FFmpeg en la carpeta tools junto a la app.".to_string())?;
    if !source.is_file() { return Err("El audio temporal ya no está disponible. Vuelve a descargarlo.".into()); }
    if !start.is_finite() || !end.is_finite() || start < 0.0 || end <= start { return Err("El tramo de audio no es válido. Ajusta el inicio y el final.".into()); }
    if ![128, 192, 256, 320].contains(&bitrate) { return Err("La calidad MP3 elegida no es válida.".into()); }

    let insertion = silence_at.clamp(start, end);
    let silence = silence_seconds.max(0.0);
    let mut filters = Vec::new();
    let mut labels = Vec::new();
    let cut = cut.map(|(a, b)| (a.clamp(start, end), b.clamp(start, end))).filter(|(a, b)| b > a);
    if let Some((cut_start, cut_end)) = cut {
        if cut_start <= start && cut_end >= end && silence <= 0.0 {
            return Err("El corte quitaría todo el audio. Deja algún tramo o inserta un silencio.".into());
        }
    }
    let ranges = if let Some((cut_start, cut_end)) = cut { vec![(start, cut_start), (cut_end, end)] } else { vec![(start, end)] };
    let insertion = cut.map(|(cut_start, cut_end)| if insertion > cut_start && insertion < cut_end { cut_start } else { insertion }).unwrap_or(insertion);
    let mut silence_added = false;
    let mut source_index = 0usize;
    for (range_start, range_end) in ranges {
        if range_end <= range_start { continue; }
        let insert_before = silence > 0.0 && !silence_added && insertion < range_start;
        if insert_before {
            let label = format!("silence{source_index}");
            filters.push(format!("anullsrc=r=48000:cl=stereo:d={silence:.3}[{label}]"));
            labels.push(format!("[{label}]"));
            silence_added = true;
        }
        let split = (silence > 0.0 && !silence_added && insertion >= range_start && insertion <= range_end).then_some(insertion);
        let first_end = split.unwrap_or(range_end);
        if first_end > range_start {
            let label = format!("source{source_index}"); source_index += 1;
            filters.push(format!("[0:a]atrim=start={range_start:.3}:end={first_end:.3},asetpts=PTS-STARTPTS[{label}]"));
            labels.push(format!("[{label}]"));
        }
        if let Some(_) = split {
            let label = format!("silence{source_index}");
            filters.push(format!("anullsrc=r=48000:cl=stereo:d={silence:.3}[{label}]"));
            labels.push(format!("[{label}]"));
            silence_added = true;
        }
        if first_end < range_end {
            let label = format!("source{source_index}"); source_index += 1;
            filters.push(format!("[0:a]atrim=start={first_end:.3}:end={range_end:.3},asetpts=PTS-STARTPTS[{label}]"));
            labels.push(format!("[{label}]"));
        }
    }
    if silence > 0.0 && !silence_added {
        let label = format!("silence{source_index}");
        filters.push(format!("anullsrc=r=48000:cl=stereo:d={silence:.3}[{label}]"));
        labels.push(format!("[{label}]"));
    }
    if labels.len() == 1 {
        filters.push(format!("{}anull[out]", labels[0]));
    } else {
        filters.push(format!("{}concat=n={}:v=0:a=1[out]", labels.join(""), labels.len()));
    }
    let filter = filters.join(";");
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(source)
        .args(["-filter_complex", &filter, "-map", "[out]", "-vn", "-codec:a", "libmp3lame", "-b:a"])
        .arg(format!("{bitrate}k"))
        .arg(destination)
        .stdout(Stdio::null()).stderr(Stdio::piped()).output()
        .map_err(|_| "No pude iniciar ffmpeg.exe.".to_string())?;
    if !output.status.success() {
        let _ = std::fs::remove_file(destination);
        return Err("FFmpeg no pudo crear el MP3. Comprueba que incluiste la distribución completa de FFmpeg.".into());
    }
    Ok(())
}

pub fn locate_tool(name: &str) -> Option<PathBuf> {
    if let Ok(executable) = env::current_exe() {
        for directory in executable.ancestors().take(6) {
            let bundled = directory.join("tools").join(name);
            if bundled.is_file() { return Some(bundled); }
            let adjacent = directory.join(name);
            if adjacent.is_file() { return Some(adjacent); }
        }
    }
    env::split_paths(&env::var_os("PATH")?).map(|directory| directory.join(name)).find(|candidate| candidate.is_file())
}
