# Specter Apps

Dos programas ligeros para Windows, escritos en Rust. Sin instalador, sin conexión a internet y sin telemetría: cada uno es un solo `.exe`.

| | Programa | Qué hace | Descarga |
| --- | --- | --- | --- |
| <img src="SpecterDocs/crates/app/assets/specterdocs-256.png" width="56" alt=""> | **[SpecterDocs](SpecterDocs)** | Explorador de archivos con pestañas, doble panel y paleta de comandos | [SpecterDocs.exe](https://github.com/NachArico/specter-apps/releases/latest/download/SpecterDocs.exe) |
| <img src="SpecterSound/assets/icon.png" width="56" alt=""> | **[SpecterSound](SpecterSound)** | Control de volumen por aplicación desde la bandeja | [SpecterSound.exe](https://github.com/NachArico/specter-apps/releases/latest/download/SpecterSound.exe) |

## Instalar

1. Descargá el `.exe` y guardalo en una carpeta fija, por ejemplo `C:\Specter`.
2. Abrilo. No pide permisos de administrador.

Los programas no están firmados, así que Windows puede mostrar «Windows protegió su PC». Si confiás en la descarga, elegí **Más información → Ejecutar de todas formas**. Cada versión publica las sumas SHA-256 en `SHA256SUMS.txt`; podés comprobarlas con `Get-FileHash SpecterDocs.exe`.

Para Windows 10 y 11 de 64 bits. Se desarrollan y prueban en Windows 11.

## Desinstalar

- **SpecterSound:** clic derecho en su icono, desmarcá «Iniciar con Windows», elegí «Salir» y borrá el `.exe`.
- **SpecterDocs:** si lo elegiste para Win+E o para abrir carpetas, primero volvé al Explorador desde la paleta (`Ctrl+P`). Después borrá el `.exe` y, si querés, la carpeta `%APPDATA%\SpecterDocs`.

## Licencia

[MIT](LICENSE)
