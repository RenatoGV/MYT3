# myt3-downloader

Aplicación de escritorio para Windows que permite pegar una URL de YouTube, revisar la vista previa, editar la pista de audio y exportarla como MP3. La interfaz está hecha con Rust y GPUI; el audio se procesa localmente.

> **Estado:** proyecto en desarrollo. No hay instalador publicado. Para ejecutar desde el código fuente hay que proporcionar manualmente las herramientas de `tools/`.

## Funciones

- Vista previa del video con título, canal y portada.
- Descarga de la pista de audio a una carpeta temporal.
- Editor con forma de onda resumida, indicador de reproducción, recorte de extremos, corte interior e inserción de silencio.
- Exportación MP3 a una ruta elegida por el usuario, con tasas de 128, 192, 256 y 320 kb/s.
- Las ediciones se aplican al exportar; el archivo temporal original se conserva.

## Tecnologías

| Tecnología | Uso |
|---|---|
| Rust 2024 | Lenguaje y lógica de la aplicación. |
| GPUI 0.2.2 | Ventana, controles e interfaz de escritorio. |
| `ureq` + Serde | Consulta de metadatos públicos de YouTube y lectura de respuestas JSON. |
| `url` | Validación y normalización de la URL. |
| yt-dlp | Obtención local de la pista de audio desde la URL. |
| Deno | Runtime JavaScript que usa yt-dlp para resolver los desafíos actuales de YouTube. |
| FFmpeg / FFprobe / FFplay | Resumen de forma de onda, duración, reproducción y exportación MP3. |
| Win32 | Menú contextual nativo del campo de URL en Windows. |

Los programas multimedia se ejecutan como procesos portables. No es necesario instalar FFmpeg globalmente ni cambiar el `PATH` del equipo.

## Requisitos

- Windows 10 u 11 de 64 bits.
- Rust estable y Cargo, instalados mediante [rustup](https://www.rust-lang.org/tools/install).
- En Windows, el linker y las bibliotecas C++ que instala Visual Studio Build Tools cuando lo solicita Rust.
- Acceso a Internet para consultar la vista previa y descargar audio.

## Preparar las herramientas portables

El repositorio no incluye los ejecutables externos: son archivos grandes, se actualizan por separado y están sujetos a sus propias licencias. Descárgalos desde los proyectos o proveedores indicados abajo, extráelos y copia los archivos con los nombres exactos en `tools/`.

```text
myt3-downloader/
└── tools/
    ├── deno.exe
    ├── ffmpeg.exe
    ├── ffplay.exe
    ├── ffprobe.exe
    └── yt-dlp.exe
```

### 1. yt-dlp

1. Abre los [releases oficiales de yt-dlp](https://github.com/yt-dlp/yt-dlp/releases/latest).
2. Descarga el asset `yt-dlp.exe` para Windows x64.
3. Déjalo en `tools/yt-dlp.exe`.

### 2. Deno

1. Abre la [guía oficial de instalación manual de Deno](https://docs.deno.com/runtime/getting_started/installation/) y su [página de releases](https://github.com/denoland/deno/releases/latest).
2. Descarga el archivo `deno-x86_64-pc-windows-msvc.zip`.
3. Extrae `deno.exe` del ZIP y déjalo en `tools/deno.exe`.

### 3. FFmpeg, FFprobe y FFplay

1. La [página oficial de FFmpeg](https://ffmpeg.org/download.html) enlaza compilaciones para Windows. Una opción de Windows es la [página de compilaciones de Gyan](https://www.gyan.dev/ffmpeg/builds/).
2. Descarga el paquete **release essentials** en formato ZIP (`ffmpeg-release-essentials.zip`). Incluye los programas FFmpeg, FFprobe y FFplay.
3. Abre la carpeta `bin` dentro del ZIP y copia `ffmpeg.exe`, `ffprobe.exe` y `ffplay.exe` a `tools/`.
4. Esta app necesita que FFmpeg tenga el codificador `libmp3lame`. El paquete Essentials de Gyan lo incluye; compruébalo en PowerShell con el comando indicado abajo.

No descargues `ffmpeg-tools.zip`: ese paquete contiene utilidades adicionales y no sustituye al paquete Essentials.

### Comprobar los ejecutables

Desde PowerShell, en la raíz del repositorio:

```powershell
.\tools\yt-dlp.exe --version
.\tools\deno.exe --version
.\tools\ffmpeg.exe -version
.\tools\ffprobe.exe -version
.\tools\ffplay.exe -version
.\tools\ffmpeg.exe -encoders | Select-String libmp3lame
```

Los cinco primeros comandos deben mostrar sus versiones. El último debe mostrar una línea que contenga `libmp3lame`.

## Compilar y ejecutar

Clona o descarga el repositorio y abre PowerShell en su carpeta. Después de preparar `tools/`, ejecuta:

```powershell
cargo run
```

Para compilar una versión optimizada:

```powershell
cargo build --release
```

El ejecutable de release queda en `target/release/`. Esta compilación aún no empaqueta los programas auxiliares ni crea un instalador.

## Flujo de la aplicación

1. **Video:** pega una URL y revisa su vista previa.
2. **Editor:** escucha y recorta la pista, marca un corte arrastrando sobre la forma de onda o añade silencio.
3. **Exportar:** elige la tasa de bits y la ruta de salida.

El archivo descargado se conserva en la carpeta temporal del sistema. La app no tiene buscador de videos ni envía el audio a un servidor propio.

## Estructura del proyecto

```text
src/
├── app.rs        # pantallas y estado de la interfaz
├── download.rs   # descarga con yt-dlp y Deno
├── editor.rs     # análisis y exportación de audio con FFmpeg
├── text_input.rs # entrada de URL y selección de texto
└── video.rs      # validación, metadatos y portada
docs/             # guías de arquitectura, edición y compilación
tools/            # ejecutables portables locales (ignorados por Git)
```

La carpeta [`docs/`](docs/00-ruta-de-aprendizaje.md) explica el proyecto desde cero, incluyendo Rust, GPUI, dependencias e instalador previsto.

## Licencias y redistribución

Este repositorio todavía no declara una licencia de proyecto; consulta al mantenedor antes de reutilizar o redistribuir el código. yt-dlp, Deno y FFmpeg conservan sus propias licencias. Las compilaciones de FFmpeg de Gyan indican licencia GPLv3; redistribuirlas dentro de un instalador requiere revisar sus condiciones y avisos. Los ejecutables se ignoran en Git y no forman parte de una publicación de este repositorio.
