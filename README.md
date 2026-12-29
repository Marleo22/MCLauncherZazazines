# Zazalauncher

Launcher de Minecraft para zazazines. Pone los mods del servidor al día, instala Forge y Java si faltan, y abre Minecraft con la cuenta de cada jugador. También puede usar el launcher oficial.

> **NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.**

## About (English)

Zazalauncher is a free, non-commercial launcher for a small private group of friends. It installs Forge 1.20.1 and our mods, and keeps them updated.

- Players sign in with their own Microsoft account. The game only starts after Minecraft services confirm that the account owns Minecraft: Java Edition.
- It can use the official Minecraft Launcher instead, from Settings.
- There is no offline mode and no support for accounts that do not own the game.
- It never asks for a Microsoft password. Sign-in happens on Microsoft's own page. The session is stored only on the player's PC, encrypted by Windows.

## Partes

- `crates/launcher`: la ventana.
- `crates/nucleo`: descarga, comprobación, instalación y perfil. Aquí están las pruebas.
- `crates/publicar`: arma y firma cada actualización.
- `paquete/paquete.json`: qué mods van a los jugadores y de dónde sale cada uno.
- `configuracion.json`: de dónde se actualiza el launcher y la clave pública. Queda dentro del `.exe`.

## Preparar la clave, una sola vez

```bash
cargo run --release -p zaza-publicar -- clave
```

Guarda `zaza.privada` en la carpeta actual y muestra la clave pública, que va en `configuracion.json`. Quien tenga la clave privada puede instalar programas en la PC de todos: no se sube ni se comparte. Haz una copia, porque si se pierde hay que repartir un launcher nuevo.

## Publicar una actualización

1. Cambia los mods en tu instalación de Bosses World y, si hace falta, `paquete/paquete.json`.
2. Arma la actualización:

   ```bash
   cargo run --release -p zaza-publicar -- arma paquete/paquete.json "C:/ruta/de/Bosses World" salida
   ```

3. Sube todo lo que quedó en `salida` a una Release nueva.

Para cambiar uno o pocos mods no hace falta el modpack: `publicar.ps1` parte de la lista publicada. La guía está en [docs/publicar-desde-el-servidor.md](docs/publicar-desde-el-servidor.md).

Con una clave de la API de CurseForge en la variable `CURSEFORGE_API_KEY`, los mods de CurseForge también se bajan solos. La clave se usa solo en este paso y no va dentro del launcher. Se pide en [console.curseforge.com](https://console.curseforge.com).

Se publica desde la instalación de un jugador, no desde el servidor: el servidor no tiene los mods de gráficos ni de interfaz.

Lo que está en Modrinth o CurseForge se encuentra solo. Lo que no esté en ninguno va en `fuentes`, con `{"pagina": "..."}` si se baja a mano, `{"url": "..."}` si tiene descarga directa, o `"propio"` si se sube con la Release. Las configuraciones solo se comparten si se nombran en `incluir`, porque las del servidor pueden tener claves.

Los mods de otros autores que se suben con la Release están en [docs/creditos.md](docs/creditos.md).

## Compilar

```bash
cargo test
cargo build --release -p zazalauncher
```

La ventana está hecha con Slint:

[![Hecho con Slint](docs/hecho-con-slint.svg)](https://slint.dev)

La licencia de Slint pide mostrar ese logo aquí o dentro del launcher; no lo quites. Las fuentes Rubik y Silkscreen tienen licencia OFL, incluida en su carpeta.
