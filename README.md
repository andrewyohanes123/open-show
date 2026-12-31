# OpenShow

A presentation app for worship services. It takes songs, Bible verses, media and slides from your schedule to the congregation's screens. Runs on Windows and Linux, written in Rust with GPUI Kit.

![Live mode: the carol selected in the schedule is on the screens, over a moving background](docs/light.webp)

<details>
<summary>Studio mode in dark, and the slide editor</summary>

![Studio mode in dark: the preview beside what is live](docs/dark.webp)
![The slide editor with a text box and a shape](docs/editor.webp)

</details>

- **Live mode and Studio mode**: show each item as soon as you select it, or check it in a preview first.
- **A separate output for each screen**: audience, stage or off, in 16:9 or 4:3, and brighter for a weak projector.
- **Songs** with search by title, number or words, and an editor with alignment, indents, tab stops and a ruler.
- **Bible verses** in one or two translations at a time, and import of whole translations in eight formats.
- **Presentations** with text boxes, pictures and shapes on a canvas you can zoom, and PowerPoint import.
- **Themes** with moving backgrounds and borders. Make your own from any picture or video, and use one for the whole schedule with a click.
- **Schedules in one file**, with their themes, pictures and videos, that open with a double click on any computer.
- **Undo** for changes to the schedule, the library and the themes, and a menu for everything with a right click.
- **Keyboard shortcuts** much like EasyWorship's, which you can change.
- **Light and dark mode**, or the same as the computer.

## Install

Download from the [Releases](https://github.com/andrewyohanes123/open-show/releases) page.

- **Windows 10 and 11 (64-bit):** run `OpenShow-…-setup.exe`, or unpack `…-windows-x86_64.zip` and open `bin\OpenShow.exe`. Only the setup makes `.openshow` files open with a double click. GStreamer is included. The files are not signed, so SmartScreen may warn you: choose *More info → Run anyway*.
- **Linux (x86_64, glibc 2.35 or newer):** unpack `…-linux-x86_64.tar.gz` and run `./install.sh`. This installs into `~/.local`, adds OpenShow to the menu, and opens `.openshow` files with it. `./install.sh --remove` takes it out again and keeps your library.

On the first start OpenShow creates a library in `%LOCALAPPDATA%\OpenShow\` (Windows) or `~/.local/share/openshow/` (Linux). It holds the King James Version and 270 public-domain hymns in English. Set `OPENSHOW_DATA_DIR` to use another folder.

On Linux, some features need other programs (package names from Arch):

| Package | Used for |
|---|---|
| `gstreamer`, `gst-plugins-base` | Required, also for building |
| `gst-plugins-good` | Playing WebM, including the backgrounds that come with OpenShow |
| `gst-libav` | Playing MP4, H.264 and AAC |
| `libreoffice-fresh` | Importing PowerPoint (PDF works without it) |
| `chromium` or a browser based on it | Capturing web pages |
| `xdg-desktop-portal` and one of its backends | Dialogs for opening and saving files |

Without the video packages OpenShow still runs. It shows a still picture in place of the video and names the missing package.

On Windows, PowerPoint import uses LibreOffice, or Microsoft PowerPoint if LibreOffice is not installed. Web pages are captured with Edge, Chrome or Brave.

## How it works

OpenShow starts with a home screen: the schedules you opened or saved last, *New schedule* and *Open a file*. Choose one with a click, or with the arrow keys and `Enter`. `Escape` goes straight to an empty schedule. The house in the toolbar brings the home screen back at any time, without changing what is on the screens, and *File → Open recent* has the same list.

1. **Library** (bottom): choose a tab, search, and press `+` or drag an item to add it to the schedule.
2. **Schedule** (left): select an item to show it. Drag to reorder: a line shows where the item will land. Press the pencil to edit. This edits the copy in the schedule, not the song in the library.
3. **Live** (top): the slides of the item on the screens. Click any slide to jump to it.
4. **Start** turns the screens on, and **Stop** turns them off. Choose what each screen shows, and its shape, brightness and theme, in the **Screens** tab.

### Right click and undo

Click anything with the right mouse button to see what you can do with it: items in the schedule, songs, verses, Bibles, media, presentations, themes, slides, and what is on a slide in the editor. The menu is about what is under the pointer and names it. Opening it never selects anything in the main window, so the screens stay as they are. The keys beside the choices work on the selected item.

Items you copy or cut in the schedule can be pasted into another schedule, too, until you close OpenShow. Other programs do not see them.

`Ctrl+Z` takes back the last change and `Ctrl+Y` does it again, up to 50 steps. *Undo* in the status bar says what comes next. This covers items added, deleted, pasted, moved, edited or given another theme, songs and presentations in the library, changes to media, and themes. Undo never brings another item or slide to the screens. Opening another schedule empties the list. What is live, the setup of the screens, imports and removed Bibles cannot be undone.

### Live mode and Studio mode

The **Studio mode** button in the toolbar switches between the two. Switching never changes what is on the screens.

| | Live mode (standard) | Studio mode |
|---|---|---|
| Selecting an item in the schedule | Shows its first slide on the screens at once | Shows it in the preview |
| `→` and `←` | Step through the live slides, then on to the next or previous item | The same, but moving to another item only changes the preview |
| *Go live*, `PageDown` | Shows the library item in the small preview | Sends the preview to the screens |
| Clicking a library item | Opens a small preview beside the library | Opens it in the preview |
| Double-clicking a song | In the library: shows it on the screens | In the schedule: edits it |

In Live mode only selecting an item, or choosing or changing its theme, changes the screens. Adding, moving, removing or editing items does not, and neither does opening a schedule. If Black or Logo is on, it stays on while you select, so you can prepare behind it. If you edit the item that is live, *Show changes* puts the new version on the screens.

**Song credits** on the Live panel shows or hides the line with the song's number, author and copyright. It starts hidden. Some song licences, such as CCLI's, require that line on the screen. Bible references always stay.

**View** in the heading of Preview and of Live changes how the slides are shown, much like the icon sizes of Windows Explorer: one large slide with a strip below, four sizes of tiles, or a list with the first line of each slide. `Ctrl` + scroll over the tiles steps through the sizes. Both panels remember their own choice.

The controls are a little smaller on screens of up to 1080p, and wherever the system enlarges everything by a fraction such as 125%.

OpenShow remembers the mode, song credits, window and panel sizes, library tab, chosen Bibles, last folder and recent schedules. It never turns the output on by itself when it starts.

If a projector is unplugged during a service, its output returns when it is connected again. With a single screen, `Ctrl+Space` switches between the output and the controls.

### 4:3 projectors and brightness

OpenShow fills each screen in its own shape, 16:9 or 4:3. On 4:3 the words use the extra height: they grow by up to half until they fill the slide. Your own previews and the editor take the shape of the audience's screen, so you see the same line breaks. To choose the shape yourself, for instance to prepare at home for the projector at church, press *16:9* or *4:3* in the toolbar. *Shape* in the **Screens** tab does the same for one screen only, and *Auto* there follows the screen again.

Slides of a presentation that only have text grow in the same way. Slides with pictures, shapes or text boxes keep the arrangement you gave them: one made for 16:9 lies in the middle of a 4:3 screen, as large as its contents allow. The *16:9* and *4:3* buttons in the slide editor change the whole presentation.

*Brightness* in the same tab goes from 50 to 300%. Above 100% it lifts the dark parts of pictures, videos and backgrounds most, which is what a weak projector loses first, and white stays white. Start with 150% and go up until the congregation can read it. It applies to that screen only; your own previews stay as they are.

### Schedule files

A saved schedule is one `.openshow` file with everything in it: the songs and slides, their themes and fonts, and every picture, video and sound they use. Copy that file to another computer and open it there. Its themes are added to the **Themes** tab if that computer does not have them yet, and its files are kept in the library folder under `received`.

- Double-click the file to open it. If OpenShow is already running, it opens there. Either way it asks before unsaved changes are lost.
- Everything in it is packed with the algorithm of gzip. Sounds and uncompressed pictures get much smaller; most videos and photos are packed tightly already and keep their size. The first save with a long video takes a while, later ones are quick.
- Fonts are in the file, too. A computer that does not have them uses them inside OpenShow only; nothing is installed. Fonts whose maker does not allow this, and very large ones, are left out. The status bar names them when you save.
- An adjusted picture or video goes into the file as it is, together with the adjustment.
- Schedules of every older version still open. Those of 0.3.1 or older do not have their files inside; save them once more to add them. Versions 0.4.0 and 0.5.0 can open new schedules, too, but without fonts that are not on that computer and without adjustments. Versions before that cannot.

### Themes and backgrounds

Click a theme in the **Themes** tab to use it for the selected item and for whatever you add next. When you select an item, its theme is marked here. Beside the list you change its font, size and colours, which reaches every item that uses it. In Live mode the screens follow at once, in Studio mode only the preview does. Words given a font of their own in the editor keep it.

- *Text border* draws a line around the letters, which keeps them readable on any background. *Slide border* draws one along the edge of the slide. Until you choose a colour for them, they take one that suits the text.
- *Use for all items* gives the whole schedule the current theme. Pictures, videos and imported slides stay as they are.
- *Copy style* gives other themes the font, weight, size, margin, shadow and borders of the current one, and its colours if you like. They keep their names and backgrounds.
- *Use the theme's colours in the selected item* in the **Schedule** menu lets all words of an item have the colour of the theme, also those with a colour of their own.

The font list shows the fonts of the computer. The list beside it has the weights of the chosen font, from *Thin* to *Black*, as far as it has them. Two fonts come with OpenShow, so they are there on every computer: *Liberation Sans*, which has the measurements of Arial, and *Inter*, which has every weight and is easy to read from afar.

*New from picture or video* in the **Themes** tab makes a theme from each file you choose. OpenShow picks dark or light text and dims the picture just enough to keep the words readable. You can change both, and *Automatic* brings its choice back.

Eleven moving backgrounds are included: a flying eagle, sea waves, clouds at sunset, a starry sky, a waterfall, a field in the wind, falling snow, doves in blue and gold, and Bethlehem under the star at dusk and by night. Three more, *Drift*, *Embers* and *Waves*, are drawn in the colours of the theme.

### Adjust pictures and videos

*Adjust* changes the brightness, contrast, colour and warmth of a picture or video. *Colour* goes from black and white to vivid, *Warmth* from a cool blue to a warm orange. You find it in the **Media** tab, beside *Picture* in the theme editor, and above a slide when a picture on it is selected. The file itself is never changed, and *Reset* brings the original look back.

- In the **Media** tab it also changes the items in the schedule that show that file. A theme keeps an adjustment of its own.
- OpenShow then prepares an adjusted copy in the background, no larger than the audience's screen. It takes much less work to play, which helps slow computers. Until the copy is ready, the original is adjusted while it plays.
- Turn the output on once at the projector you use, so OpenShow knows its size, and open the schedule a few minutes before the service. No copies are made while a video plays on the screens, so nothing disturbs it.
- Videos longer than 20 minutes and GIF files get no copy. Copies are kept in the library folder under `proxies`. Those not used for 30 days are deleted, and you can delete that folder at any time.

### The editor

Click a text to edit it, or anything else to move it. Drag the handles to resize; objects snap to the slide's edges and centre, and to each other. Imported PowerPoint slides are pictures, but you can put text boxes, pictures and shapes on top of them.

Zoom from 25% to 400% with `Ctrl` + scroll, the slider, or the keys below. Drag with the middle mouse button to move around, or hold `Space` and drag. While you are writing, press `Esc` first, because `Space` types a space.

*Theme* in the bar at the top gives all slides of the item another theme. You see it at once, and it stays when you press *Save and close*. Songs in the library have no theme of their own, so the button is not there for them.

Words, shapes and outlines have twelve colours to choose from. *More colours* opens all others. *Theme* gives the selected words the colour of the theme again, and *Use the theme's colours* does so for all words on all slides.

The ruler above the slide sets the selected paragraph's left and right indent, first line and tab stops. Click `cm` to switch to inches.

## Keyboard shortcuts

Most of these are EasyWorship 7's. The arrow keys are the other way round: left and right step through slides, up and down through the schedule. Open **View → Keyboard shortcuts** to search the list, assign other keys, or go back to the standard ones. If a key is already in use, OpenShow says where.

| Live | |
|---|---|
| `PageDown` | Go live |
| `→` / `←` | Next / previous slide, then the next / previous item |
| `↓` / `↑` | Next / previous item in the schedule |
| `Home` / `End` | First / last slide |
| A number, then `Enter` | Go to that slide |
| `V` / `C`, a number, then `Enter` | Go to that verse / chorus |
| `Ctrl+L` | Show logo |
| `Ctrl+B` | Black screen |
| `Ctrl+Shift+C` | Clear text |
| `Ctrl+Space` | Switch between output and controls |

| Schedule and alerts | |
|---|---|
| `Ctrl+O` / `Ctrl+S` | Open / save schedule |
| `Ctrl+E` | Edit the selected item |
| `Ctrl+D` | Duplicate it |
| `Ctrl+X` / `Ctrl+C` | Cut / copy it |
| `Ctrl+V` | Paste after it |
| `Ctrl+Delete` | Delete it |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo the last change |
| `Ctrl+N` | Open alerts |
| `Ctrl+M` | New message on the live screen |
| `Ctrl+F` | New message for the stage only |

| Editor | |
|---|---|
| `Ctrl+S` | Save and close |
| `Ctrl+=` / `Ctrl+-` | Zoom in / out |
| `Ctrl+0` / `Ctrl+1` | Fit the slide / 100% |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo |
| `Ctrl+D` | Duplicate |
| `Ctrl+]` / `Ctrl+[` | Bring forward / send backward |
| Arrow keys, `Delete` | Nudge or delete the selected object |
| `Ctrl+Enter` | New slide, or split at the cursor |
| `Tab` / `Shift+Tab` | Move the line right / left |
| `Ctrl+Tab` | Insert a tab |
| `Ctrl+B` / `I` / `U` | Bold / italic / underline |
| `Ctrl+L` / `E` / `R` / `J` | Align left / centre / right / justify |

You can give a key to every other command too, such as Studio mode, song credits, starting the output or opening a library tab.

## Fill your library

- **Songs:** *Import songs* reads plain text, RTF, OpenLyrics, OpenSong, text files from your SongSelect account, and ZIP files full of these. It recognises section names (`Verse 1`, `Chorus`, …) and skips songs you already have with the same words.
- **PowerPoint:** *Import PowerPoint* in the Presentations tab reads PPTX, PPT, ODP and PDF.
- **Bibles:** *Import Bible* in the Scriptures tab reads whole translations, one or several files at a time. See the formats below. You can also download the Indonesian AYT and TSI there after accepting their licences.
- **Verses:** type a reference (`john 3:16`, `yoh 3:16-17`) or a few words of the verse. Choose a second translation to show both.
- **Several verses in one item:** put `;` between passages and `,` between verses, as in `john 3:16,18; 1 cor 13:4-7; psalm 23:1`. Or pick them in the list: `Ctrl` + click adds a verse, `Shift` + click adds all up to it. Every slide keeps its own reference.
- **CCLI reports:** *Usage report* saves the songs you have shown to a CSV file, with CCLI numbers and dates. A song counts after 10 seconds on the screens.

### Bible formats

| Format | Files |
|---|---|
| Zefania, OSIS, USFX, OpenSong | One XML file, with any ending |
| USFM | One file for each book; choose them all at once |
| MyBible | `.SQLite3` |
| MySword | `.bbl.mybible` |
| CSV | Book, chapter, verse and text in each row; also OpenLP's two files |

Each of these can also be in a ZIP file. Locked modules and e-Sword files cannot be read.

Before it saves, OpenShow shows the name, abbreviation, language and copyright it found, how many books and verses there are, and what is missing. If the abbreviation is taken, you can replace that Bible or keep both. To rename or remove a Bible later, point at it in the list.

Import only translations your church may use.

## Move from and to EasyWorship

**From EasyWorship:** export your profile with EasyWorship's Profile Transfer Tool, then open the `.ewprofile` file with *Import songs*. Schedules (`.ewsx`) and the `Songs.db` of an installed profile work too. After the songs, OpenShow offers the pictures, videos, sounds and PowerPoint files it found. It never changes the original files.

Themes, fonts, Bibles, and schedule items other than songs and media are not imported. Open profiles from EasyWorship 2009 or older in a newer version first.

**To EasyWorship:** *Export to EasyWorship* saves all songs as an `.ewprofile`. Import it as a new profile with the Profile Transfer Tool, then run *Rebuild search keys* from Profiles ▸ Utilities so that search works. The format follows a real EasyWorship 7 profile but **has not been tested in EasyWorship itself**, so make a backup first.

## Limits

- **SongSelect:** only through files you download yourself. Direct access needs an agreement with CCLI.
- **Live streams:** capture the output window with OBS. There is no NDI.
- **Web pages** are shown as pictures and are not interactive.
- **PowerPoint:** each slide becomes a picture, without animations.
- **Line breaks in the hymns** are worked out from their metre. Hymns with an irregular metre may need tidying in the editor.

## Sources and licences

| What | Source | Licence |
|---|---|---|
| King James Version | [eBible.org](https://ebible.org), `eng-kjv2006` | Public domain. In the United Kingdom the Crown holds the printing rights |
| Hymns | [Open Hymnal Project](http://openhymnal.org) | Public domain. Files that do not clearly say so are left out |
| Alkitab Yang Terbuka (AYT) | eBible.org, downloaded by the user | CC BY-NC |
| Terjemahan Sederhana Indonesia (TSI) | eBible.org, downloaded by the user | CC BY-SA. The Old Testament is incomplete |
| Doves | Adapted from a [clip by Nesnad](https://commons.wikimedia.org/wiki/File:Flying-pigeons-tokyo-japan-slowmotion-2021-5-28.webm), Wikimedia Commons | CC BY-SA 4.0 |
| Bethlehem at dusk | Sky adapted from [ESO/ P. Horálek](https://www.eso.org/public/videos/la_silla_horalek_1/) | CC BY 4.0 |
| Bethlehem by night | Sky adapted from [ESO/B.Tafreshi](https://www.eso.org/public/videos/uhd_bt_paranal_03/) | CC BY 4.0 |
| Starry sky | Adapted from [ESO/B. Tafreshi (twanight.org)](https://www.eso.org/public/videos/bt_lasilla_crux/) | CC BY 4.0 |
| Flying eagle | Adapted from [Bald Eagles](https://www.flickr.com/photos/usfwsmidwest/18731656064) by the U.S. Fish and Wildlife Service, Midwest Region | Public domain |
| Sea waves | Adapted from [One Minute of Zen](https://www.nps.gov/media/video/view.htm?id=460A9902-74E1-4406-84AB-2F9A6E8EBD9D) by the National Park Service | Public domain |
| Clouds at sunset | Adapted from [Clouds Over Mountain Peaks at Sunset](https://www.nps.gov/media/video/view.htm?id=4C25871C-EAC7-4E76-84BE-0F77DAC5384F) by the National Park Service | Public domain |
| Waterfall | Adapted from [Lower Falls](https://www.nps.gov/media/video/view.htm?id=DA88A39A-11E3-439B-9CFD-E56913A4BBDD) by the National Park Service | Public domain |
| Field in the wind | Adapted from [Valle San Luis](https://www.nps.gov/media/video/view.htm?id=22359BF2-2D09-4B78-8E40-25DE0EF25A7B) by the National Park Service | Public domain |
| Falling snow | Adapted from [Snow Falling](https://www.nps.gov/media/video/view.htm?id=150603C1-5BF3-4960-8F08-C3AD47F64AA9) by the National Park Service | Public domain |
| Selawik font | [Microsoft](https://github.com/microsoft/Selawik) | SIL OFL 1.1 |
| Liberation Sans font | [Liberation Fonts](https://github.com/liberationfonts/liberation-fonts) 2.1.5 | SIL OFL 1.1 |
| Inter font | [The Inter Project Authors](https://github.com/rsms/inter) 4.1, unchanged | SIL OFL 1.1 |
| Lucide icons | From GPUI Kit | ISC |
| [GStreamer](https://gstreamer.freedesktop.org) and FFmpeg | Only in the Windows packages, unchanged | LGPL, see the `licenses` folder |

[CREDITS.md](assets/backgrounds/CREDITS.md) says what was changed in the video clips.

**TB and TB2** are © Lembaga Alkitab Indonesia and are not included. Import them from your church's own file. For permission, write to info@alkitab.or.id.
**Kidung Jemaat and Nyanyikanlah Kidung Baru** are not included either, because no licence allows it. Import them from files your church may use.

You need a licence, for example from CCLI, to show copyrighted songs to a congregation.

OpenShow is not affiliated with EasyWorship. EasyWorship and other product names belong to their owners.

## Development

```sh
cargo run --release
cargo test
cargo clippy --all-targets -- -D warnings

# Read a real EasyWorship profile, export it and read it back
EASYWORSHIP=profile.ewprofile cargo test --test easyworship -- --ignored --nocapture

# Import media and PowerPoint; needs all the programs above and ffmpeg
OPENSHOW_DATA_DIR=$(mktemp -d) cargo test --test media_import -- --ignored

# Rebuild the starting library from the KJV's USFX file and Open Hymnal's ABC files
cargo run --release --bin seed -- eng-kjv2006_usfx.xml abc-folder/ assets/preset.db
```

GitHub Actions tests every push to `main` and builds it for Linux and Windows. To release, raise `version` in `Cargo.toml` and push a tag with the same number:

```sh
git tag v0.5.3 && git push origin v0.5.3
```
