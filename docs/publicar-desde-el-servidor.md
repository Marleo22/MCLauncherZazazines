# Publicar mods desde la PC del servidor

Guía para quien mantiene el servidor, persona o Claude. No hace falta tener el modpack: se parte de la lista ya publicada y se cambia solo lo necesario. A los jugadores les llega al abrir Zazalauncher.

## Preparar la PC, una sola vez

1. Carpeta `%USERPROFILE%\Zazalauncher` con `zaza.privada`. La pone el dueño a mano.
2. GitHub CLI: `winget install GitHub.cli` y luego `gh auth login`. El inicio de sesión lo hace el dueño.
3. Opcional, solo para agregar mods que estén únicamente en CurseForge: la variable de usuario `CURSEFORGE_API_KEY`. La pone el dueño.
4. Bajar el programa, y repetirlo antes de cada publicación para tener el más nuevo:

   ```powershell
   Invoke-WebRequest -UseBasicParsing https://raw.githubusercontent.com/Marleo22/MCLauncherZazazines/main/publicar.ps1 -OutFile "$HOME\Zazalauncher\publicar.ps1"
   ```

## Publicar

Primero sin `-Publicar`: arma el cambio, lo muestra y no sube nada.

```powershell
powershell -ExecutionPolicy Bypass -Command "& '$HOME\Zazalauncher\publicar.ps1' -Propio 'C:\ruta\doki-1.6.0.jar' -Quita 'mods/doki-*.jar' -Novedad '26 dic|Doki 1.6.0|Ventana nueva en /doki.'"
```

Si muestra solo lo esperado, se repite con `-Publicar` al final, dentro de las comillas.

| Opción | Para qué |
|---|---|
| `-Propio` | Un mod hecho por nosotros, como Doki, o uno de [creditos.md](creditos.md). Se sube con la Release. |
| `-Pon` | Un mod de otra persona. Se busca en Modrinth y CurseForge; nunca se sube el archivo. |
| `-Quita` | Saca un mod de la lista. Al actualizar uno, hay que quitar el anterior si el nombre cambia. |
| `-Modpack` | Enlace directo al `.zip` oficial del modpack. De ahí salen las configuraciones y la música para quien no lo tiene. Solo se cambia cuando el autor saca otra versión y el dueño lo pide. |
| `-Menu` | Pone el menú principal de zazazines con lo que haya en `arte/menu`. Se repite cuando cambian las frases o las imágenes. |
| `-Launcher` | Manda a todos el launcher de prueba que haya en `launcher-prueba`. Desde 0.3.1, el botón principal pide "Actualizar launcher" y se cambia al tocarlo; de 0.2.0 a 0.3.0 se cambian solos al abrirse; los anteriores se bajan a mano una vez. Solo cuando el dueño dice que ya lo probó. |
| `-Novedad` | `fecha\|título\|texto`. Sale en el inicio del launcher. Se guardan las 3 más nuevas. |

Para varios a la vez: `-Pon 'a.jar','b.jar'`.

## Reglas

1. **El servidor va primero.** Se publica cuando el servidor ya reinició con el mod nuevo y abrió bien. Si no abrió, no se publica.
2. **El mismo archivo.** Se publica el `.jar` que está corriendo en el servidor, no otra compilación con el mismo nombre.
3. **Solo lo que usa el jugador.** Los mods que son solo del servidor (`solo_servidor` en `paquete/paquete.json`) no se publican. Un mod propio nuevo que sea solo del servidor se agrega a esa lista.
4. **Cambios del chat, textos, menús o configuración del servidor no se publican.** Solo los mods.
5. **Agregar o quitar un mod de otra persona lo decide el dueño.** Actualizar uno propio que él ya pidió activar, no necesita otra pregunta.
6. **Con `-Propio`, de otras personas solo los mods de [creditos.md](creditos.md)**, sin modificar. Para agregar uno ahí, el dueño confirma el permiso o la licencia.
7. **Nunca abrir, mostrar, copiar ni subir `zaza.privada` ni la clave de CurseForge.** Quien tenga la primera puede instalar programas en la PC de todos. `publicar.ps1` la usa sin mostrarla.
8. **Nada privado en este repositorio ni en las novedades:** es público. Ni direcciones, ni contraseñas, ni datos de jugadores.
9. **Una publicación a la vez.** Si falla, se revisa la página de Releases antes de repetir.

## Regresar un cambio

No se borra la Release: el launcher rechaza listas más viejas que la que ya vio. Se publica otra con el `.jar` anterior y quitando el nuevo.

## Lo que no se hace desde aquí

Cambiar la versión de Minecraft o de Forge, o rehacer el modpack completo. Eso se arma con `zaza-publicar arma` desde la instalación de un jugador; antes hay que ponerla igual a la lista publicada, o se perderían los cambios hechos desde el servidor.
