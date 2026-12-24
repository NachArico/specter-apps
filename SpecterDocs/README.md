# SpecterDocs

Explorador de archivos para Windows, ligero y rápido, escrito en Rust con egui.

- Pestañas y doble panel, con copiar y mover de un panel al otro.
- Paleta de comandos: carpetas frecuentes y todas las acciones desde el teclado.
- Filtro inmediato al escribir, vista de detalles o miniaturas y panel de vista previa.
- Menú contextual de Windows, papelera, ZIP y deshacer.
- Opcional: abrir SpecterDocs con `Win+E` y al hacer doble clic en una carpeta. Se activa y se deshace desde la paleta.

## Atajos

| Acción | Tecla |
| --- | --- |
| Paleta de comandos | `Ctrl+P` |
| Filtrar | Escribir, o `Ctrl+F` |
| Escribir una ruta | `Ctrl+L` |
| Pestaña nueva / cerrar / siguiente | `Ctrl+T` / `Ctrl+W` / `Ctrl+Tab` |
| Doble panel / cambiar de panel | `Ctrl+Mayús+D` / `F6` |
| Copiar / mover al otro panel | `F7` / `Mayús+F7` |
| Vista previa | `Alt+P` |
| Detalles / miniaturas | `Ctrl+Mayús+6` / `Ctrl+Mayús+2` |
| Nueva carpeta / renombrar | `Ctrl+Mayús+N` / `F2` |
| Archivos ocultos | `Ctrl+H` |
| Deshacer | `Ctrl+Z` |

## Compilar

Hace falta Rust con la cadena `x86_64-pc-windows-gnu` y [MinGW-w64](https://www.mingw-w64.org/) en el PATH (`windres` incrusta el icono).

```powershell
cargo build --release
```

El resultado queda en `target\release\specterdocs.exe`.

## Código

- `crates/core`: listado y ordenación, sin interfaz.
- `crates/platform`: integración con Windows.
- `crates/ui`: interfaz.
- `crates/app`: ejecutable.
