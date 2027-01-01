# Rovy guide

[Em português](GUIA.md) · [Back to the project](../README.md)

[Install](#install) · [The bar](#the-bar) · [Search](#search) · [Wallpapers](#wallpapers) · [Animated wallpapers](#animated-wallpapers) · [Themes](#themes) · [Player](#player) · [System](#system) · [Update or remove](#update-or-remove) · [Problems](#problems)

## Install

1. Open the [latest release](https://github.com/ArthurEnsolarado/Rovy/releases/latest). Under **Assets**, download
   `Rovy-…-windows-x64.zip`. The **Source code** files are for developers.
2. Right-click the zip, choose **Extract All** and open the extracted folder.
3. Open `rovy.exe`. Rovy has no digital signature, so Windows may show **Windows protected your PC**. If you downloaded it
   from the page above and want to go on, click **More info**, then **Run anyway**.
4. The bar appears at the top of the screen. To have it every day, right-click an empty part of the bar, choose
   **Rovy settings** and turn on **General → Start with Windows**.

![General settings](guia/en/geral.png)

Rovy installs itself in `%LOCALAPPDATA%\Programs\Rovy` and runs from there, so you can delete the zip and the folder.

To check the download, compare this with the SHA-256 written in the release:

```powershell
Get-FileHash .\Rovy-*-windows-x64.zip
```

## The bar

**Left: your apps**

![Left side of the bar](guia/en/barra-esquerda.png)

| Do this | And |
|---|---|
| Click the cat | search opens |
| Right-click the cat or an empty part of the bar | shortcuts to Windows tools and **Rovy settings** |
| Rest the mouse on an app | live previews of its windows |
| Right-click an app | see its windows, pin or unpin it |
| Middle-click an app | open another window |

**Middle: time and music**

![Middle of the bar](guia/en/barra-meio.png)

Click it for the clock and calendar, or for the whole player when music is on.

**Right: the PC**

![Right side of the bar](guia/en/barra-direita.png)

Click a gauge to open its panel. What does not fit goes into `+2`. The arrow opens the tray, and the far corner shows
the desktop. The mouse wheel over the bar changes the volume.

![Calendar, weather, timer and controls](guia/en/paineis.png)

Choose the gauges in **Rovy settings → Bar**.

## Search

Press **Win** and type. It finds apps, folders, files, projects and Windows settings. Tab switches between the groups.

![Search](guia/en/busca.png)

It also understands `18% of 240`, `timer 10 min`, `focus 25`, `todo medicine 10pm` and `event dentist fri 2:30pm`.

## Wallpapers

1. Open **Rovy settings** and, in **Appearance**, click **Choose** next to Wallpapers.
2. Pick a category or type what you want in the search field.
3. On the small screens at the top, click one to change only that monitor. **All screens** changes every one.
4. Click a picture. Rovy downloads the original and applies it.

![Wallpaper gallery](guia/en/papeis.png)

What you used stays in **Saved**.

## Animated wallpapers

1. In the gallery, open **Animated**.
2. Paste a link from YouTube, X or another site, or click **Choose file…** for a video or GIF from your PC.
3. Set the sound, speed, quality and frames per second right there.

![Animated wallpapers](guia/en/animados.png)

It pauses when nobody can see it or during a full-screen game. **Turn off** brings the still wallpaper back.

## Themes

Open **Rovy settings**. In **Appearance**, click a look: it changes at once.

![Themes](guia/en/aparencia.png)

## Player

Click the song in the middle of the bar. With lyrics on, click a line to jump to it. The mouse wheel over the player
changes only the music volume.

![Player with lyrics](guia/en/player.png)

To search and play your playlists from here, [connect your Spotify account](../README.md#spotify). It needs Premium.

## System

Click CPU, RAM or network on the bar. Each part has its own page, and the list shows the heaviest programs. Click one to show
its window, open its folder or end it.

![System panels](guia/en/sistema.png)

## Update or remove

**Update:** download the new version, extract it and open `rovy.exe`. It closes the old one and takes its place. Coming from
0.2.6 or earlier, close Rovy first.

**Remove:**

1. In **Rovy settings → General**, turn off **Start with Windows**.
2. Click **Close Rovy**. The Windows taskbar comes back.
3. Delete the folder `%LOCALAPPDATA%\Programs\Rovy` and the Rovy shortcut in the Start menu.
4. Your settings and saved wallpapers are in `%APPDATA%\Rovy`. Delete that folder too if you do not want them.

## Problems

**The Windows taskbar did not come back.** Press Win + R, paste this and press Enter:

```
"%LOCALAPPDATA%\Programs\Rovy\rovy.exe" --restore
```

**The Win key opens the Windows menu.** A program running as administrator is in front. Windows does not give the keyboard to
common apps in that case. Click another window and try again.

**The bar is gone.** It hides during full-screen games and videos. Press Win to bring it back.

**Something else?** [Open an issue](https://github.com/ArthurEnsolarado/Rovy/issues) with your Windows version and what you
were doing. Cover names and messages in your screenshots.
