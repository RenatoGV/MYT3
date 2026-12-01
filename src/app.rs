use std::{path::PathBuf, process::{Child, Command, Stdio}, sync::Arc, time::{Duration, Instant}};

use gpui::{Context, FontWeight, Image, MouseButton, Render, Window, div, img, prelude::*, px, rgb};

use crate::{download, editor, text_input::{Submit, UrlInput}, video::{self, VideoPreview}};

#[derive(Clone, Copy, PartialEq, Eq)]
enum AppStage { Link, Editor, Export }

pub struct AppView {
    stage: AppStage,
    url_input: gpui::Entity<UrlInput>,
    status: String,
    preview: Option<VideoPreview>,
    preview_url_text: Option<String>,
    canonical_url: Option<String>,
    downloading: bool,
    downloaded_file: Option<PathBuf>,
    duration_seconds: Option<f64>,
    edit_start: f64,
    edit_end: f64,
    silence_at: f64,
    silence_seconds: f64,
    cut_start: f64,
    cut_end: f64,
    cut_enabled: bool,
    bitrate: u16,
    exporting: bool,
    preview_process: Option<Child>,
    waveform: Vec<f32>,
    playhead_seconds: f64,
    playback_started_at: Option<Instant>,
    playback_origin: f64,
    dragging_cut: bool,
    cut_anchor: f64,
    waveform_drag_moved: bool,
    request_id: u64,
}

impl AppView {
    pub fn new(url_input: gpui::Entity<UrlInput>, _cx: &mut Context<Self>) -> Self {
        Self {
            stage: AppStage::Link,
            url_input,
            status: "Pega un enlace de YouTube para ver su portada.".into(),
            preview: None,
            preview_url_text: None,
            canonical_url: None,
            downloading: false,
            downloaded_file: None,
            duration_seconds: None,
            edit_start: 0.0,
            edit_end: 0.0,
            silence_at: 0.0,
            silence_seconds: 0.0,
            cut_start: 0.0,
            cut_end: 0.0,
            cut_enabled: false,
            bitrate: 192,
            exporting: false,
            preview_process: None,
            waveform: Vec::new(),
            playhead_seconds: 0.0,
            playback_started_at: None,
            playback_origin: 0.0,
            dragging_cut: false,
            cut_anchor: 0.0,
            waveform_drag_moved: false,
            request_id: 0,
        }
    }

    fn load_preview(&mut self, cx: &mut Context<Self>) {
        let url = self.url_input.read(cx).content.clone();
        self.preview_url_text = Some(url.clone());
        let normalized = match video::normalize_youtube_url(&url) {
            Ok(url) => url,
            Err(message) => {
                self.status = message;
                self.preview = None;
                self.canonical_url = None;
                self.downloaded_file = None;
                cx.notify();
                return;
            }
        };

        self.canonical_url = Some(normalized.clone());
        self.downloaded_file = None;
        self.request_id += 1;
        let request_id = self.request_id;
        self.status = "Consultando título y portada…".into();
        self.preview = None;
        cx.notify();

        let request = cx
            .background_executor()
            .spawn(async move { video::fetch_preview(&normalized) });

        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                if this.request_id != request_id {
                    return;
                }
                match result {
                    Ok(preview) => {
                        this.status = "Vista previa cargada. Ya puedes descargar el audio temporal.".into();
                        this.preview = Some(preview);
                    }
                    Err(message) => {
                        this.status = message;
                        this.preview = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_download(&mut self, cx: &mut Context<Self>) {
        if self.downloading {
            return;
        }
        let Some(url) = self.canonical_url.clone() else {
            self.status = "Carga primero la vista previa del video.".into();
            cx.notify();
            return;
        };

        self.downloading = true;
        self.downloaded_file = None;
        self.status = "Descargando audio a una carpeta temporal…".into();
        cx.notify();

        let request = cx
            .background_executor()
            .spawn(async move { download::download_audio(&url) });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                this.downloading = false;
                match result {
                    Ok(path) => {
                        this.stage = AppStage::Editor;
                        this.status = "Midiendo la duración y preparando la forma de onda…".into();
                        this.downloaded_file = Some(path.clone());
                        this.duration_seconds = None;
                        this.waveform.clear();
                        let audio_path = path;
                        let probe_path = audio_path.clone();
                        let probe = cx.background_executor().spawn(async move { editor::probe_duration(&probe_path) });
                        cx.spawn(async move |this, cx| {
                            let duration = probe.await;
                            match duration {
                                Ok(duration) if duration.is_finite() && duration > 0.0 => {
                                    let wave_path = audio_path.clone();
                                    let wave_request = cx.background_executor().spawn(async move { editor::analyze_waveform(&wave_path, duration) });
                                    let waveform = wave_request.await;
                                    let _ = this.update(cx, |this, cx| {
                                        this.duration_seconds = Some(duration);
                                        this.edit_start = 0.0;
                                        this.edit_end = duration;
                                        this.silence_at = duration / 2.0;
                                        this.cut_start = duration / 3.0;
                                        this.cut_end = duration * 2.0 / 3.0;
                                        this.playhead_seconds = 0.0;
                                        match waveform {
                                            Ok(peaks) => { this.waveform = peaks; this.status = "Forma de onda lista. Selecciona y edita el audio.".into(); }
                                            Err(message) => this.status = message,
                                        }
                                        cx.notify();
                                    });
                                }
                                Ok(_) => { let _ = this.update(cx, |this, cx| { this.status = "FFprobe devolvió una duración no válida.".into(); cx.notify(); }); }
                                Err(message) => { let _ = this.update(cx, |this, cx| { this.status = message; cx.notify(); }); }
                            }
                        }).detach();
                    }
                    Err(message) => {
                        this.status = message;
                        this.downloaded_file = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        if let Some(mut process) = self.preview_process.take() {
            if let Some(started) = self.playback_started_at.take() {
                self.playhead_seconds = (self.playback_origin + started.elapsed().as_secs_f64()).min(self.edit_end);
            }
            let _ = process.kill();
            let _ = process.wait();
            self.status = "Reproducción pausada. Pulsa continuar para reanudar.".into();
            cx.notify();
            return;
        }
        let Some(source) = self.downloaded_file.clone() else { return; };
        let Some(_duration) = self.duration_seconds else {
            self.status = "Aún no se conoce la duración; revisa ffprobe.exe en tools.".into();
            cx.notify();
            return;
        };
        let Some(ffplay) = editor::locate_tool("ffplay.exe") else {
            self.status = "Falta ffplay.exe. Añádelo a tools para escuchar la pista.".into();
            cx.notify();
            return;
        };
        let mut start = self.playhead_seconds.clamp(self.edit_start, self.edit_end);
        if start >= self.edit_end { start = self.edit_start; }
        let end = self.edit_end;
        match Command::new(ffplay).args(["-nodisp", "-autoexit", "-ss"]).arg(format!("{start:.3}"))
            .args(["-t"]).arg(format!("{:.3}", (end - start).max(0.1))).arg(source)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            Ok(child) => {
                self.preview_process = Some(child);
                self.playback_origin = start;
                self.playback_started_at = Some(Instant::now());
                self.status = "Reproduciendo el tramo seleccionado…".into();
                self.start_playback_clock(cx);
            }
            Err(_) => self.status = "No pude iniciar ffplay.exe.".into(),
        }
        cx.notify();
    }

    fn start_playback_clock(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            let keep_running = this.update(cx, |this, cx| {
                let Some(started) = this.playback_started_at else { return false; };
                this.playhead_seconds = (this.playback_origin + started.elapsed().as_secs_f64()).min(this.edit_end);
                let child_finished = this.preview_process.as_mut().and_then(|child| child.try_wait().ok()).flatten().is_some();
                let reached_end = this.playhead_seconds >= this.edit_end;
                let finished = child_finished || reached_end;
                if finished {
                    if reached_end {
                        if let Some(mut child) = this.preview_process.take() { let _ = child.kill(); }
                    }
                    this.preview_process = None;
                    this.playback_started_at = None;
                    this.status = "Reproducción terminada.".into();
                    cx.notify();
                    false
                } else {
                    cx.notify();
                    true
                }
            }).unwrap_or(false);
            if !keep_running { break; }
        }).detach();
    }

    fn seek_to(&mut self, seconds: f64, cx: &mut Context<Self>) {
        if let Some(mut process) = self.preview_process.take() {
            let _ = process.kill();
            let _ = process.wait();
        }
        self.playback_started_at = None;
        self.playhead_seconds = seconds.clamp(self.edit_start, self.edit_end);
        self.status = format!("Posición: {}", format_time(self.playhead_seconds));
        cx.notify();
    }

    fn waveform_pointer_down(&mut self, seconds: f64, shift: bool, cx: &mut Context<Self>) {
        self.cut_anchor = seconds.clamp(self.edit_start, self.edit_end);
        self.waveform_drag_moved = shift;
        self.dragging_cut = true;
        if shift { self.cut_enabled = true; }
        cx.notify();
    }

    fn waveform_pointer_move(&mut self, seconds: f64, cx: &mut Context<Self>) {
        if !self.dragging_cut { return; }
        let point = seconds.clamp(self.edit_start, self.edit_end);
        if (point - self.cut_anchor).abs() > 0.15 { self.waveform_drag_moved = true; }
        if self.waveform_drag_moved {
            self.cut_enabled = true;
            self.cut_start = point.min(self.cut_anchor);
            self.cut_end = point.max(self.cut_anchor);
        }
        cx.notify();
    }

    fn waveform_pointer_up(&mut self, cx: &mut Context<Self>) {
        if self.dragging_cut && !self.waveform_drag_moved { self.seek_to(self.cut_anchor, cx); }
        self.dragging_cut = false;
        self.waveform_drag_moved = false;
        cx.notify();
    }

    fn export_mp3(&mut self, cx: &mut Context<Self>) {
        if self.exporting { return; }
        let Some(source) = self.downloaded_file.clone() else { return; };
        let Some(duration) = self.duration_seconds else {
            self.status = "Espera a que FFprobe mida la duración del audio.".into();
            cx.notify();
            return;
        };
        let start = self.edit_start.clamp(0.0, duration);
        let end = self.edit_end.clamp(start, duration);
        if end <= start { self.status = "El tramo debe durar más de cero segundos.".into(); cx.notify(); return; }
        let suggested = source.file_stem().and_then(|s| s.to_str()).map(|s| format!("{s}.mp3"));
        let directory = source.parent().unwrap_or_else(|| std::path::Path::new("."));
        let receiver = cx.prompt_for_new_path(directory, suggested.as_deref());
        self.status = "Elige el nombre y la carpeta del MP3…".into();
        cx.spawn(async move |this, cx| {
            let destination = match receiver.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => {
                    let _ = this.update(cx, |this, cx| { this.status = "Exportación cancelada.".into(); cx.notify(); });
                    return;
                }
                _ => {
                    let _ = this.update(cx, |this, cx| { this.status = "No pude abrir el diálogo para elegir dónde guardar.".into(); cx.notify(); });
                    return;
                }
            };
            let mut destination = destination;
            destination.set_extension("mp3");
            let settings = this.update(cx, |this, cx| {
                this.exporting = true;
                this.status = format!("Exportando MP3 a {} kb/s…", this.bitrate);
                cx.notify();
                (this.edit_start, this.edit_end, this.cut_enabled.then_some((this.cut_start, this.cut_end)), this.silence_at, this.silence_seconds, this.bitrate)
            });
            let Ok((start, end, cut, silence_at, silence_seconds, bitrate)) = settings else { return; };
            let result = cx.background_executor().spawn(async move {
                editor::export_mp3(&source, &destination, start, end, cut, silence_at, silence_seconds, bitrate)
                    .map(|_| destination)
            }).await;
            let _ = this.update(cx, |this, cx| {
                this.exporting = false;
                match result {
                    Ok(path) => this.status = format!("MP3 guardado en {}", path.display()),
                    Err(message) => this.status = message,
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }
}

impl Drop for AppView {
    fn drop(&mut self) {
        if let Some(mut process) = self.preview_process.take() {
            let _ = process.kill();
        }
    }
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current_url = self.url_input.read(cx).content.clone();
        if self.preview_url_text.as_deref().is_some_and(|loaded| loaded != current_url) {
            self.preview = None;
            self.canonical_url = None;
            self.preview_url_text = None;
            self.downloaded_file = None;
            self.duration_seconds = None;
            self.waveform.clear();
            self.stage = AppStage::Link;
            self.status = "Enlace modificado. Carga de nuevo la vista previa.".into();
        }
        let stage_content = match self.stage {
            AppStage::Link => link_stage(self, cx),
            AppStage::Editor => editor_stage(self, cx),
            AppStage::Export => export_stage(self, cx),
        };

        div()
            .on_action(cx.listener(|this, _: &Submit, _, cx| this.load_preview(cx)))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x0d1117))
            .text_color(rgb(0xe6edf3))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(28.0))
                    .py(px(18.0))
                    .border_b_1()
                    .border_color(rgb(0x26313d))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .size(px(34.0))
                                    .rounded_lg()
                                    .bg(rgb(0x57d6a1))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(0x0d1117))
                                    .font_weight(FontWeight::BOLD)
                                    .child("M"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("MYT3"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x8b98a7))
                                            .child("AUDIO WORKSPACE"),
                                    ),
                            ),
                    )
                    .child(stage_badges(self.stage)),
            )
            .child(
                div()
                    .flex_1()
                    .id("main-scroll")
                    .overflow_y_scroll()
                    .px(px(36.0))
                    .py(px(32.0))
                    .child(stage_content),
            )
            .child(
                div()
                    .px(px(28.0))
                    .py(px(14.0))
                    .border_t_1()
                    .border_color(rgb(0x26313d))
                    .text_xs()
                    .text_color(rgb(0x788694))
                    .child("Procesamiento local · FFmpeg portable · sin carga de audio al servidor"),
            )
    }
}

fn preview_card(preview: &VideoPreview) -> gpui::Div {
    let thumbnail: Arc<Image> = preview.thumbnail.clone();
    div()
        .flex()
        .items_center()
        .gap_4()
        .rounded_xl()
        .border_1()
        .border_color(rgb(0x26313d))
        .bg(rgb(0x111820))
        .p(px(16.0))
        .child(img(thumbnail).size(px(150.0)).rounded_lg())
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(preview.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(0x8b98a7))
                        .child(preview.author.clone()),
                ),
        )
}

fn stage_badges(stage: AppStage) -> gpui::Div {
    let label = match stage { AppStage::Link => "01 · VIDEO", AppStage::Editor => "02 · EDITOR", AppStage::Export => "03 · EXPORTAR" };
    div().rounded_full().border_1().border_color(rgb(0x344252)).px(px(12.)).py(px(6.))
        .text_xs().text_color(rgb(0x57d6a1)).child(label)
}

fn link_stage(this: &AppView, cx: &mut Context<AppView>) -> gpui::Div {
    let preview_panel = if let Some(preview) = &this.preview { preview_card(preview) } else {
        div().rounded_xl().border_1().border_color(rgb(0x26313d)).bg(rgb(0x111820)).p(px(16.))
            .text_sm().text_color(rgb(0x9aa7b5)).child(this.status.clone())
    };
    let action_label = if this.downloading { "Descargando audio…" } else if this.downloaded_file.is_some() { "Continuar al editor →" } else { "Descargar audio y abrir editor →" };
    div().w_full().flex().justify_center().child(
        div().w_full().max_w(px(820.)).flex().flex_col().gap_6()
            .child(div().flex().flex_col().gap_2()
                .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("1 · Elige el video"))
                .child(div().text_sm().text_color(rgb(0x9aa7b5)).child("Pega una URL de YouTube. Revisa la portada y el título antes de continuar.")))
            .child(div().flex().flex_col().gap_3().rounded_xl().border_1().border_color(rgb(0x2d3946)).bg(rgb(0x151c24)).p(px(20.))
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(0xaab7c4)).child("ENLACE DEL VIDEO"))
                .child(this.url_input.clone())
                .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.load_preview(cx)))
                    .cursor_pointer().rounded_lg().bg(rgb(0x57d6a1)).px(px(16.)).py(px(10.))
                    .text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(0x0d1117)).child("Mostrar vista previa →")))
            .child(preview_panel)
            .when(this.preview.is_some(), |panel| panel.child(
                div().flex().items_center().gap_3()
                    .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        if this.downloaded_file.is_some() { this.stage = AppStage::Editor; cx.notify(); }
                        else { this.start_download(cx); }
                    })).cursor_pointer().rounded_lg().bg(if this.downloading { rgb(0x344252) } else { rgb(0x57d6a1) })
                        .px(px(16.)).py(px(10.)).text_sm().font_weight(FontWeight::SEMIBOLD)
                        .text_color(if this.downloading { rgb(0xe6edf3) } else { rgb(0x0d1117) }).child(action_label))
                    .child(div().flex_1().text_xs().text_color(rgb(0x9aa7b5)).child(this.status.clone()))
            ))
    )
}

fn editor_stage(this: &AppView, cx: &mut Context<AppView>) -> gpui::Div {
    let Some(duration) = this.duration_seconds else {
        return div().w_full().flex().justify_center().child(
            div().w_full().max_w(px(820.)).flex().flex_col().gap_5()
                .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("2 · Preparando el editor"))
                .child(div().rounded_xl().border_1().border_color(rgb(0x26313d)).bg(rgb(0x111820)).p(px(18.))
                    .text_sm().text_color(rgb(0xaab7c4)).child(this.status.clone()))
                .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| { this.stage = AppStage::Link; cx.notify(); }))
                    .cursor_pointer().text_sm().text_color(rgb(0x57d6a1)).child("← Volver al video"))
        );
    };
    let timeline = waveform_timeline(this, cx);
    let control = |label: &'static str, action: fn(&mut AppView, &mut Context<AppView>)| {
        div().on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| action(this, cx)))
            .cursor_pointer().rounded_lg().border_1().border_color(rgb(0x344252))
            .bg(rgb(0x18212b)).px(px(11.)).py(px(7.)).text_sm().text_color(rgb(0xe6edf3)).child(label)
    };
    div().w_full().flex().justify_center().child(
        div().w_full().max_w(px(980.)).flex().flex_col().gap_5()
            .child(div().flex().items_center().justify_between()
                .child(div().flex().flex_col().gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("2 · Edita el audio"))
                    .child(div().text_sm().text_color(rgb(0x9aa7b5)).child(if duration > 0. { format!("Duración total: {}", format_time(duration)) } else { this.status.clone() })))
                .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| { this.stage = AppStage::Link; cx.notify(); }))
                    .cursor_pointer().text_sm().text_color(rgb(0x57d6a1)).child("← Cambiar video")))
            .child(div().rounded_xl().border_1().border_color(rgb(0x26313d)).bg(rgb(0x111820)).p(px(18.))
                .flex().flex_col().gap_4()
                .child(timeline)
                .child(div().flex().items_center().gap_2()
                    .child(control("− Inicio", |this, cx| { this.edit_start = (this.edit_start - 1.0).max(0.0).min(this.edit_end - 0.1); cx.notify(); }))
                    .child(div().text_xs().text_color(rgb(0x57d6a1)).child(format!("Inicio {}", format_time(this.edit_start))))
                    .child(control("+ Inicio", |this, cx| { this.edit_start = (this.edit_start + 1.0).min(this.edit_end - 0.1); cx.notify(); }))
                    .child(control("− Final", |this, cx| { this.edit_end = (this.edit_end - 1.0).max(this.edit_start + 0.1); cx.notify(); }))
                    .child(div().text_xs().text_color(rgb(0x57d6a1)).child(format!("Final {}", format_time(this.edit_end))))
                    .child(control("+ Final", |this, cx| { this.edit_end = (this.edit_end + 1.0).min(this.duration_seconds.unwrap_or(this.edit_end)); cx.notify(); })))
                .child(div().flex().items_center().gap_2()
                    .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| { this.cut_enabled = !this.cut_enabled; cx.notify(); }))
                        .cursor_pointer().rounded_md().px(px(10.)).py(px(7.))
                        .bg(if this.cut_enabled { rgb(0xf07178) } else { rgb(0x18212b) })
                        .text_sm().text_color(rgb(0xe6edf3)).child(if this.cut_enabled { "Cancelar corte" } else { "Activar corte" }))
                    .child(div().text_xs().text_color(rgb(0x9aa7b5)).child(if this.cut_enabled { format!("Se quitará {}–{}", format_time(this.cut_start), format_time(this.cut_end)) } else { "Arrastra sobre la forma de onda para marcar un corte; haz clic para mover el indicador.".into() })))
                .child(div().flex().items_center().gap_2()
                    .child(div().text_xs().text_color(rgb(0xaab7c4)).child("SILENCIO"))
                    .child(control("− 5 s", |this, cx| { this.silence_at = (this.silence_at - 5.0).max(this.edit_start); cx.notify(); }))
                    .child(div().text_xs().text_color(rgb(0x57d6a1)).child(format!("En {}", format_time(this.silence_at))))
                    .child(control("+ 5 s", |this, cx| { this.silence_at = (this.silence_at + 5.0).min(this.edit_end); cx.notify(); }))
                    .children([0.0, 1.0, 3.0, 5.0].into_iter().map(|seconds| {
                        let selected = (this.silence_seconds - seconds).abs() < 0.01;
                        div().on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| { this.silence_seconds = seconds; cx.notify(); }))
                            .cursor_pointer().rounded_md().px(px(9.)).py(px(6.))
                            .bg(if selected { rgb(0x57d6a1) } else { rgb(0x18212b) })
                            .text_xs().text_color(if selected { rgb(0x0d1117) } else { rgb(0xe6edf3) })
                            .child(if seconds == 0.0 { "0 s".into() } else { format!("{seconds:.0} s") })
                    })))
            )
            .child(div().flex().items_center().justify_between()
                .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.toggle_playback(cx)))
                    .cursor_pointer().rounded_lg().bg(rgb(0x57d6a1)).px(px(16.)).py(px(10.))
                    .font_weight(FontWeight::SEMIBOLD).text_color(rgb(0x0d1117))
                    .child(if this.preview_process.is_some() { "Ⅱ Pausar" } else { "▶ Reproducir" }))
                .child(div().text_sm().text_color(rgb(0xaab7c4)).child(format!("{} / {}", format_time(this.playhead_seconds), format_time(this.edit_end))))
                .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| { this.stage = AppStage::Export; cx.notify(); }))
                    .cursor_pointer().rounded_lg().bg(rgb(0x57d6a1)).px(px(16.)).py(px(10.))
                    .font_weight(FontWeight::SEMIBOLD).text_color(rgb(0x0d1117)).child("Continuar a exportar →")))
            .child(div().text_xs().text_color(rgb(0x9aa7b5)).child(this.status.clone()))
    )
}

fn waveform_timeline(this: &AppView, cx: &mut Context<AppView>) -> gpui::Div {
    if this.waveform.is_empty() {
        return div().h(px(150.)).w_full().rounded_lg().bg(rgb(0x0d1117)).flex().items_center().justify_center()
            .text_sm().text_color(rgb(0x9aa7b5)).child(this.status.clone());
    }
    let duration = this.duration_seconds.unwrap_or(1.0).max(0.1);
    let playhead_index = ((this.playhead_seconds / duration) * (this.waveform.len().saturating_sub(1) as f64)).round() as usize;
    div().w_full().h(px(150.)).rounded_lg().bg(rgb(0x0d1117)).p(px(10.))
        .flex().items_center().gap(px(1.))
        .children(this.waveform.iter().enumerate().map(|(index, peak)| {
            let seconds = duration * index as f64 / this.waveform.len().max(1) as f64;
            let in_trim = seconds >= this.edit_start && seconds <= this.edit_end;
            let removed = this.cut_enabled && seconds >= this.cut_start && seconds <= this.cut_end;
            let is_playhead = index == playhead_index;
            let amplitude_height = (peak * 112.0).max(3.0);
            let color = if is_playhead { rgb(0xf0c674) } else if removed { rgb(0xf07178) } else if in_trim { rgb(0x57d6a1) } else { rgb(0x344252) };
            div().flex_1().h_full().flex().items_center().justify_center()
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| this.waveform_pointer_down(seconds, event.modifiers.shift, cx)))
                .on_mouse_move(cx.listener(move |this, _, _, cx| this.waveform_pointer_move(seconds, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.waveform_pointer_up(cx)))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.waveform_pointer_up(cx)))
                .child(div().w(px(if is_playhead { 2.5 } else { 3.0 })).h(px(if is_playhead { 126.0 } else { amplitude_height })).rounded_full().bg(color))
        }))
}

fn export_stage(this: &AppView, cx: &mut Context<AppView>) -> gpui::Div {
    div().w_full().flex().justify_center().child(
        div().w_full().max_w(px(820.)).flex().flex_col().gap_6()
            .child(div().flex().items_center().justify_between()
                .child(div().flex().flex_col().gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("3 · Exporta el MP3"))
                    .child(div().text_sm().text_color(rgb(0x9aa7b5)).child("Elige la calidad y después la carpeta y el nombre del archivo.")))
                .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| { this.stage = AppStage::Editor; cx.notify(); }))
                    .cursor_pointer().text_sm().text_color(rgb(0x57d6a1)).child("← Volver al editor")))
            .child(div().rounded_xl().border_1().border_color(rgb(0x26313d)).bg(rgb(0x111820)).p(px(20.))
                .flex().flex_col().gap_4()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Resumen de edición"))
                .child(div().text_xs().text_color(rgb(0xaab7c4)).child(format!("Se exportará de {} a {}{}", format_time(this.edit_start), format_time(this.edit_end), if this.cut_enabled { format!("; se quita {}–{}", format_time(this.cut_start), format_time(this.cut_end)) } else { String::new() })))
                .child(div().text_xs().text_color(rgb(0xaab7c4)).child(if this.silence_seconds > 0.0 { format!("Se insertan {:.0} s de silencio en {}.", this.silence_seconds, format_time(this.silence_at)) } else { "No se añadirá silencio.".into() }))
            )
            .child(div().flex().items_center().gap_3()
                .child(div().text_sm().text_color(rgb(0xaab7c4)).child("Calidad MP3"))
                .children([128u16, 192, 256, 320].into_iter().map(|kbps| {
                    let selected = this.bitrate == kbps;
                    div().on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| { this.bitrate = kbps; cx.notify(); }))
                        .cursor_pointer().rounded_md().px(px(12.)).py(px(9.))
                        .bg(if selected { rgb(0x57d6a1) } else { rgb(0x18212b) })
                        .text_sm().text_color(if selected { rgb(0x0d1117) } else { rgb(0xe6edf3) })
                        .child(format!("{kbps} kb/s"))
                }))
            )
            .child(div().on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.export_mp3(cx)))
                .cursor_pointer().rounded_lg().bg(if this.exporting { rgb(0x344252) } else { rgb(0x57d6a1) })
                .px(px(18.)).py(px(12.)).text_sm().font_weight(FontWeight::SEMIBOLD)
                .text_color(if this.exporting { rgb(0xe6edf3) } else { rgb(0x0d1117) })
                .child(if this.exporting { "Exportando…" } else { "Elegir carpeta y exportar MP3" }))
            .child(div().text_sm().text_color(rgb(0x9aa7b5)).child(this.status.clone()))
    )
}

fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    format!("{:02}:{:02}:{:02}", total / 3600, (total / 60) % 60, total % 60)
}

