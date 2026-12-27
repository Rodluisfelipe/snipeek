<div align="center">
<img src="assets/icon.png" width="96" alt="">

# Snipeek

**Capturas de pantalla y vista previa con la barra espaciadora para Windows, en un solo programa pequeño y nativo.**

[English](README.md)

**[Descargar para Windows](https://github.com/Rodluisfelipe/snipeek/releases/latest/download/snipeek.exe)** · [Todas las versiones](../../releases)

<img src="assets/hero.es.png" alt="Snipeek en una imagen: ver archivos con Espacio, capturar con Impr Pant y tapar datos personales. Más de 200 tipos de archivo, 1,2 MB, 23 idiomas, sin cuenta.">
</div>

- **Pulsa Impr Pant**: selecciona, dibuja y copia. También puede buscar y tapar datos personales por ti.
- **Pulsa Espacio sobre un archivo**: lo ves sin abrirlo. Más de 200 tipos de archivo.
- **Un solo archivo de cerca de 1 MB.** Sin instalador, sin .NET, sin motor de navegador, sin cuenta y sin telemetría.

## Por qué otro más

Snipeek trabaja con procesos cortos. La parte que queda junto al reloj solo espera teclas. Al cerrar una vista previa o una captura, ese proceso termina y Windows recupera toda la memoria.

Medido en un portátil con Windows 11: las vistas previas aparecieron en 0,1 a 0,3 segundos y usaron de 10 a 25 MB con documentos, código y modelos 3D. Las fotos grandes y los PDF llegaron a 82 MB.

## Capturas

<img src="assets/snip.png" alt="Una captura con flecha, recuadro y datos personales tapados">

| Tecla | Qué hace |
|---|---|
| `Impr Pant` | Empezar. Haz clic en una ventana o arrastra un área. Se copia de inmediato |
| `A` `B` `H` `T` `N` | Flecha, recuadro, resaltar, escribir, pasos numerados |
| `D` | Buscar y tapar datos personales |
| `X` | Tapar algo a mano |
| `P` | Fijar la imagen encima de las demás ventanas |
| `1` a `5`, rueda del ratón | Color |
| `Ctrl+Z`, `Ctrl+S`, `Esc` | Deshacer, guardar, cerrar |

Antes de seleccionar: `A` toma toda la pantalla, `R` repite la última área y `C` copia el color bajo el puntero.

También puedes copiar el texto de una imagen. Lo lee Windows en tu computador, en los idiomas que tengas instalados.

### Tapar datos personales

Snipeek busca correos, teléfonos, cédulas, tarjetas, cuentas bancarias, direcciones IP, direcciones de calles, contraseñas después de una etiqueta y llaves de API. Encima pinta un bloque sólido, así que no hay desenfoque que revertir.

**Puede pasar algo por alto. Los nombres nunca se detectan.** Mira la imagen antes de compartirla.

## Vista previa

Selecciona un archivo en el Explorador y pulsa `Espacio`. Púlsalo otra vez, o `Esc`, para cerrar. Las flechas pasan al archivo siguiente.

La lista completa de formatos está en el [README en inglés](README.md#file-preview).

## Instalar

Descarga `snipeek.exe` de la página de versiones y ábrelo. Para que inicie con Windows, haz clic derecho en su icono junto al reloj.

Necesita Windows 10 versión 1809 o posterior, de 64 bits. **Por ahora solo se ha probado en Windows 11.**

## Privacidad

Snipeek nunca se conecta a internet. La única excepción es el asistente para programadores, que está apagado hasta que tú lo enciendas: `Shift` + clic derecho en el icono junto al reloj. Usa el programa [Claude Code](https://claude.com/claude-code) que ya tengas, con tu cuenta, y solo envía la captura y tu pregunta cuando pulsas `Enter`.

## Licencia

[MIT](LICENSE)
