# SpecterSound

Control de volumen ligero para la bandeja de Windows, escrito en Rust con las API nativas.

| Acción | Cómo |
| --- | --- |
| Abrir o cerrar el panel | Clic en el icono, o `Win+Alt+V` |
| Silenciar todo | Clic central en el icono |
| Subir o bajar el volumen general | Rueda sobre el icono, o teclas de volumen |
| Silenciar una aplicación | Clic en su icono dentro del panel |
| Enviar una aplicación a otra salida | Clic en el nombre de la aplicación |
| Cambiar de salida o de micrófono | Clic en el nombre del dispositivo |
| Silenciar el micrófono | `Win+Alt+N` |
| Opciones y salir | Clic derecho en el icono |

Dentro del panel: `Tab` o flechas para moverse, izquierda/derecha para el volumen, `Espacio` para silenciar, `Entrar` para elegir la salida, `Esc` para cerrar.

## Compilar

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

`node tools/make-icon.mjs` regenera el icono a partir de los SVG de `assets`.

## Código

- `src/main.rs`: bandeja, menú, teclas de volumen e indicador.
- `src/panel.rs`: panel emergente.
- `src/audio.rs`: Windows Core Audio.
- `src/gfx.rs`: dibujo con Direct2D.
- `src/util.rs`: registro y cadenas.
- `tools/lld_shim.rs`: permite compilar sin Visual Studio ni MinGW.
