# Rovy

A new bar, search and Alt+Tab for Windows 11, in the colors of your wallpaper.
Made in Rust with Direct2D: no account, no ads. English, Spanish and Portuguese.

[![version](https://img.shields.io/github/v/release/ArthurEnsolarado/Rovy?style=flat&color=E8B27D&label=version)](https://github.com/ArthurEnsolarado/Rovy/releases/latest) [![downloads](https://img.shields.io/github/downloads/ArthurEnsolarado/Rovy/total?style=flat&color=E8B27D&label=downloads)](https://github.com/ArthurEnsolarado/Rovy/releases) [![license](https://img.shields.io/github/license/ArthurEnsolarado/Rovy?style=flat&color=E8B27D&label=license)](LICENSE)

**[Download for Windows](https://github.com/ArthurEnsolarado/Rovy/releases/latest)** · [Guide with pictures](docs/GUIDE.md) · [Leia em português](LEIAME.md)

![The dial, open](docs/mostrador.png)

| Search | Wallpapers |
|---|---|
| ![Search](docs/busca.png) | ![Wallpapers](docs/papeis.png) |

| Live wallpapers | Spotify and player |
|---|---|
| ![Live wallpapers](docs/animados.png) | ![Spotify](docs/spotify.png) |

The program draws these pictures itself, with sample data. The paintings are public domain, from the Cleveland Museum of Art.

## Use

New here? The [guide](docs/GUIDE.md) shows how to install, set up, update and remove it, step by step.

Made for Windows 11. On Windows 10 the icons and fonts adapt, but the rest is untested there. Download the zip from
[Releases](https://github.com/ArthurEnsolarado/Rovy/releases), extract it and open `rovy.exe`. It is not digitally
signed, so Windows may say it does not recognize it. Rovy keeps its own copy in `%LOCALAPPDATA%\Programs\Rovy` and always
starts from there, so you can delete what you downloaded; opening a newer version updates that copy. To remove it, turn off
**Start with Windows**, close Rovy and delete that folder. To leave, use **Close Rovy** in the settings: the Windows taskbar
comes back. YouTube, websites and Spotify use WebView2, which ships with Windows 11.

The language follows Windows. To change it, right-click the empty part of the bar and choose **Rovy settings**.

To build it, with [Rust](https://rustup.rs) installed:

```powershell
cargo build --release
.\target\release\rovy.exe
```

- **Win**: search. Opens apps, files, windows and Settings pages, and understands
  `18% of 240`, `timer 10 min`, `focus 25`, `todo medicine 10pm`, `event dentist fri 2:30pm`, `shutdown`.
- **Many monitors**: each one has its own bar and dial, at its own scale. Search and Alt+Tab open where the mouse is.
- **Player**: cover, title or lyrics next to the clock. Click it, or rest the mouse on it, for the whole player. The
  wheel changes only the music volume. Lyrics are optional and come from LRCLIB.
- **Spotify**: connect your account to search, play your playlists, like songs and play without the Spotify app open.
  See below.
- **Alt+Tab**: windows in order of use, with live previews. Keep Alt down and type to filter; Delete closes a window.
- **Dial** (in the middle): clock, calendar, lyrics, timer, volume, login codes, next appointment. Drop files on it to
  keep them at hand.
- **Tasks and reminders**: write the time with it ("call Ana in 20 min", "bill tomorrow"). Rovy must be open to remind you.
- **Tray**: every program icon, what it says, and its own menu.
- **System** (click CPU, RAM or network): processor, memory, graphics card and disk by name, with the heaviest programs.
  If something freezes for more than 0.7 s, it says whether it was the whole PC or just Rovy.
- **Pinned apps**: the first time, the bar starts with the ones from Windows. Right-click an app to change that.

With a program running as administrator in front, Windows does not give the keyboard to common apps: the Win key and
Alt+Tab are the Windows ones again. In full screen (games, video) the bar hides; the Win key brings it up with the search.

## Themes and wallpapers

Sixteen looks: Aero Glass and Frutiger Aero, with the 16 Windows 7 glass colors, Liquid Glass, Dark Glass, Luna, Classic,
Modern dark and light, Pure black, Instrument, Terminal, Neon, Nordic, Sakura, Coffee and Paper.

The gallery suggests wallpapers that match the theme and searches Wallhaven, Danbooru, Wikimedia Commons, NASA, the Cleveland
Museum of Art and Bing's photo of the day: safe content only. Images the archives tag as AI-made are left out. A small
typo does not stop the search.
**Restore mine** returns the wallpaper you had before.

In the **Animated** tab, pick a video or GIF from the PC or paste a link: YouTube, X or any page. When nobody can see it, or
with a game in full screen, it stops.

## Spotify

Spotify asks each person to use their own free developer app, and its playback needs **Premium**. The panel walks you through it:

1. At [developer.spotify.com/dashboard](https://developer.spotify.com/dashboard), click **Create app**.
2. Under **Redirect URIs**, paste `http://127.0.0.1:8898/callback` and save.
3. Copy the **Client ID**, paste it in Rovy and sign in, in your browser.

You type the password only on Spotify's site. The access key is stored encrypted by Windows for your user and lasts 6 months;
**Sign out** erases it. While music plays through Rovy, lyrics stay off, because Spotify's rules do not allow them together.
Rovy is not made or endorsed by Spotify.

## If something goes wrong

The Windows taskbar comes back by itself when Rovy closes, even if it crashes. If it does not:

```powershell
.\rovy.exe --restore
```

## What leaves the PC

Nothing, until you turn it on:

| Feature | Goes to | What is sent |
|---|---|---|
| Weather | open-meteo.com | the city name or its center |
| Lyrics | lrclib.net | title, artist and duration |
| Spotify | spotify.com, scdn.co | what you search, play and like, with your account |
| Coins | coingecko.com | which coins |
| GitHub | api.github.com | your user name |
| Wallpaper gallery | wallhaven.cc, donmai.us, wikimedia.org, nasa.gov, clevelandart.org, bing.com | what you search, only with the gallery open |
| YouTube live wallpapers | YouTube | the video, as in a browser tab |
| X live wallpapers | vxtwitter.com, fxtwitter.com, video.twimg.com | the post number |
| Other live links | the link's site and its video server | the request for the page and the video |
| Calendar | the ICS address you paste | only the read request |

**Use the nearest city** asks Windows for the position only when you click, compares it with a list of cities inside the
program and forgets it. Rovy never stores or sends your coordinates.

## Security

- Downloads only over HTTPS and with a size limit. File names are made here and the type is checked by its content.
- DLLs only from System32: a fake DLL next to the .exe is ignored.
- Forged messages from other programs do not close, freeze or hide the bar.
- Copied login codes stay out of the clipboard history and the cloud.
- Calendar addresses are plain text in `config.toml`. Treat that file like a password.

This does not protect you from a malicious program already running with your account.

## Develop

`.\testar.ps1` runs the unit tests, draws every screen into `render\`, and tests and attacks the interface on an invisible
desktop. Nothing shows on your screen. With `-Internet` it also tests the real servers.

To add a language, copy `src/idiomas/en.tsv`, translate the second column and add a line in `src/idioma.rs`. A test lists
whatever is missing. The code and its comments are in Portuguese.

## License

[MIT](LICENSE).
