<p align="center"><img src="app/icons/icon.png" width="112" alt=""></p>

<h1 align="center">Uncrate</h1>

<p align="center"><b>Find any file on your Unraid NAS in the time it takes to type its name,<br>and open it as if it were on your Mac.</b></p>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-11%2B-black?logo=apple" alt="macOS 11 or later">
  <img src="https://img.shields.io/badge/for-Unraid-f15a2c" alt="For Unraid">
  <img src="https://img.shields.io/badge/status-beta-orange" alt="Status: beta">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-b7410e" alt="Built with Rust and Tauri">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-blue" alt="Licence: MIT"></a>
</p>

<p align="center">
  <img src="https://hits.sh/github.com/VinneyUK/Uncrate.svg?label=visitors&color=f15a2c" alt="Visitors to this page">
  <a href="https://github.com/VinneyUK/Uncrate/releases"><img src="https://img.shields.io/github/downloads/VinneyUK/Uncrate/total?label=downloads&color=f15a2c" alt="Downloads"></a>
  <a href="https://github.com/VinneyUK/Uncrate/stargazers"><img src="https://img.shields.io/github/stars/VinneyUK/Uncrate?label=stars&color=f15a2c" alt="Stars on GitHub"></a>
</p>

<p align="center">
  <a href="#why-uncrate">Why</a> ·
  <a href="#open-it-like-its-on-your-mac">Opening files</a> ·
  <a href="#a-closer-look">Screenshots</a> ·
  <a href="#install">Install</a> ·
  <a href="#using-uncrate">Using it</a>
</p>

![Uncrate's larger view, with search results from the NAS and the Mac in one list](docs/search.png)

## Why Uncrate

**Searching a big NAS from a Mac is slow.** Finder has to walk the share over the network, folder by folder. On a server with millions of files that can take minutes, and Spotlight doesn't index most network shares, so it often finds nothing at all. You end up clicking through folders from memory.

**Uncrate searches an index, not the disks.** If you run [Diskover](https://github.com/diskoverdata/diskover-community) on your Unraid server, it already keeps a catalogue of every file and folder. Uncrate asks that catalogue, so results come back as you type, however large the NAS is.

- **Results as you type.** Nothing on the share is walked when you search.
- **Works when the NAS isn't connected.** Find the file first, then connect with one click to open it.
- **One list for both places.** NAS files and Mac files together, so you can see what is only on one, or on both.
- **No new server software.** It uses the Diskover index and the NFS share you already have.

## Open it like it's on your Mac

Finding the file is half the job. Uncrate also keeps the NAS connected as an ordinary folder on your Mac, so a result opens the same way a local file would. No browser, no Unraid web page, no hunting for the share in Finder first.

- **Open from anywhere.** Press ⌥⇧Space in any app, type a few letters, and open the file. You never leave what you were doing.
- **Opens in your own apps.** A film opens in your player, a project in your editor, a spreadsheet in your spreadsheet app, straight from the NAS.
- **Look before you open.** Press Space for Quick Look on a NAS file, as in Finder.
- **Drag it where you need it.** Drag a result into an email, a chat, an editor or a Finder window.
- **Show it in Finder.** Jump to the file's folder on the NAS with Return, with the file selected.
- **Copy its path,** as a Mac path or as the Unraid path (`/mnt/user/…`) for a terminal or a Docker template.
- **The NAS is just there.** With Auto Connect on, the share is connected whenever you are on your network, with no password and no "Connect to Server".
- **Thunderbolt, if you have it.** With a Thunderbolt cable straight from the Mac to the server, Uncrate can connect over that link as well as over LAN or Wi-Fi, and switch between them from the connection menu. This needs the [Thunderbolt Net](https://github.com/ibigsnet/ThunderboltNet) plugin on Unraid.

## A closer look

| The small menu, for a quick find | Refine: narrow by size, date, kind, and folders to search in or leave out |
|---|---|
| ![The small menu](docs/menu.png) | ![Refine](docs/refine.png) |

| The Index page: how fresh the index is, and Index now | Settings: everything in view |
|---|---|
| ![The Index page](docs/index.png) | ![Settings](docs/settings.png) |

Light, dark and an Unraid-coloured look:

![The light look](docs/search-light.png)

The screenshots use sample files.

## Who it's for

People with an Unraid server holding a large media, music, photo or project library, who use a Mac and are tired of waiting for Finder.

## What it isn't

- **It needs Diskover.** Without it, only the Mac is searched.
- **Results are as fresh as the index.** The Index page shows when the NAS was last indexed, and can start indexing from the Mac.
- **It finds by name, folder, size, date and kind.** It doesn't search inside files on the NAS.
- **Opening needs the NAS connected.** Searching doesn't. Opening, Quick Look and dragging a NAS file do.
- **It's a beta,** built and used on one Mac and one Unraid server so far. Expect rough edges, and please [open an issue](../../issues) when you find one.

## Install

### What you need

- An Unraid NAS with NFS on (Settings > NFS) and NFS export on for a share
- [Diskover](https://github.com/diskoverdata/diskover-community) and Elasticsearch on the NAS, indexed at least once. Without them, only the Mac is searched.
- macOS 11 or later
- Optional, for a direct Thunderbolt link: the [Thunderbolt Net](https://github.com/ibigsnet/ThunderboltNet) plugin on the server, and the server's Thunderbolt address in Uncrate's Settings

### Download it

Get the latest zip from the [Releases page](https://github.com/VinneyUK/Uncrate/releases), unzip it and move Uncrate to your Applications folder. The one download runs on both Apple silicon and Intel Macs.

Uncrate isn't signed with an Apple developer account, so macOS stops it the first time you open it. Open System Settings, go to Privacy & Security, scroll down and choose Open Anyway. Or run this once in Terminal:

    xattr -dr com.apple.quarantine /Applications/Uncrate.app

### Or build it yourself

    brew install rust
    git clone https://github.com/VinneyUK/Uncrate.git
    cd Uncrate
    bash build.sh

This installs `Uncrate.app` in the main Applications folder (`/Applications`) and opens it. Run it again after changing the code. An app built on your own Mac isn't stopped by macOS the way a download is. You need Apple's command line tools (`xcode-select --install`).

`bash release.sh` builds the same app as a zip and publishes it as a GitHub release (it needs GitHub's `gh` tool, and `rustup` to build for both kinds of Mac).

### Set up

Uncrate asks for your NAS's address the first time. "Find" looks for it on your network. It then works out the rest:

| Setting | If you leave it blank |
|---|---|
| Name to show | The NAS's own name |
| Shared folder | Used automatically if only one is shared over NFS |
| Folder on this Mac | `/Volumes/` and the name of the share |
| Diskover index | Port 9200 on the NAS |
| The shared folder's path in Diskover | `/data` and the share, which fits a Diskover container that sees `/mnt/user` as `/data` |

## Using Uncrate

| Key | What it does |
|---|---|
| ⌥⇧Space | Open or close Uncrate |
| ⌘E | Switch between the small menu and the larger view |
| ↑ ↓ | Move through the results |
| ↩ or double-click | Show in Finder |
| ⌘↩ | Open the file |
| Space, or ⌘Y while typing | Quick Look. ↑ ↓ then moves to the next file. |
| ⌘-click, ⇧-click, ⇧↑ ⇧↓ | Select several files |
| ⌘A | Select every file, once you've clicked one or used the arrows |
| ⌘D | Add to Favourites, or remove |
| ⌘C | Copy the files, ready to paste in Finder |
| ⌥⌘C | Copy the Mac paths |
| ⌘, | Settings |
| Esc | Close |

- Every word has to appear in the name or the folder. `*` and `?` work as wildcards.
- `"midnight tram"` finds that exact phrase, `-remix` leaves a word out, and `.flac` shows only FLAC files.
- Every file has its own row, wherever it is. Folders always come first, in name order. In the larger view, click a column heading to sort by it, and again to flip it. Uncrate remembers your last sort.
- The rail down the left side filters by place (both, the NAS, this Mac) and by type: folders, audio, video, images, documents and archives (zip, 7z, rar, tar and the like). Click a lit type again to clear it. The small menu uses the same filters. Each type has its own icon colour in the list.
- **Refine**, in the larger view (the button with three lines beside the search box): add rows that each test one thing. Name, name or folder, text content, file extension, content kind, file size, modified, created, last opened and tags, with "contains", "is", "is not", "begins with", "ends with", "contains prefixes", "contains words" and "contains all" for names. Below the rows: where to look and which folders to exclude, Finder tag colours, and a limit such as the 1,000 most recently opened. Rows work with or without anything typed in the search box.
  - Diskover keeps no tags, file contents or creation dates, so a search that asks for one of those leaves the NAS out and the footer says so. "Last opened" on the NAS is the access time Diskover recorded.
- An icon at the start of each row in the larger view says where the file is: a server for the NAS, a laptop for this Mac. Click the small heading above the icons to sort by place.
- **Browsing folders**, in the larger view: double-click a folder, or press Enter on it, to open it in Uncrate. The footer becomes a path trail: click any step to jump to it, or the first step (your search) to go back to the results. Back and Forward are the arrows before the search box (⌘[ and ⌘]), and step through the searches and folders you have been to, ⌘↑ goes up a folder, and Esc returns to the results. ⌘W, or the cross at the top right, closes the larger view. While a folder is open the search box looks only inside it. Folders on the NAS are listed from the Diskover index, so they are as they were when the NAS was last indexed and work without the NAS connected. Folders on this Mac are read as they are now. In the small menu, opening a folder switches to the larger view.
- **Columns**: right-click the column headings to choose which show (Where, which is off to start with, Folder, File Path, Date Modified, Date Created, Date Last Opened, Size, Kind, Tags). Drag the edge of a heading to resize it. Auto-Size Columns puts the widths back. Click a heading to sort by it.
- The menu bar icon's diamond is filled in while the NAS is connected and an outline when it isn't. The light in the window is green on LAN or Wi-Fi, blue on Thunderbolt, and red when connecting failed or the NAS could not be searched.
- If files in Downloads, Documents or Desktop are missing from results, macOS has not let Uncrate into that folder, and Spotlight then leaves its files out without saying so. Uncrate says when this happens and offers to open Privacy settings (Privacy & Security, Files and Folders). `build.sh` signs each build as the same app so the permission is kept between builds.
- **Auto Connect NAS** (in Settings, off to start with): Uncrate connects over LAN or Wi-Fi when it opens. If the NAS is not reachable yet it checks every two seconds for the first minute and a half, then every twenty seconds, and connects as soon as it answers, such as when you get home or it finishes starting up. If you disconnect by hand it stays disconnected until you connect again or reopen Uncrate. If a try fails it says why, the light goes red, and it tries again after five minutes. Click the light to see why it has not connected.
- **Identical files**: in the larger view a file that shares its name with another in the list has a dot on its icon. Hollow means the same size, not read yet. Green means the copies were read in full and are identical, amber that they are not the same file. Hover over a dot for a one-line explanation, and click a hollow one to read the copies and check. A result is remembered until a copy's size or date changes.
- Nothing is cut off, and long lists stay quick: only the rows in view are drawn. Both views start with the first matches and load more as you scroll towards the end, until every match is listed. The footer of the larger view says how many there are in all.
- The star in the rail shows your favourites. Add one with ⌘D or the right-click menu. Favourites are kept on this Mac.
- Double-click a file to show it in Finder. Right-click it for Open, Open With, copying Mac or Unraid paths, searching only that folder, finding other copies and comparing them.
- The dots button has more filters, such as "In both places" and "Sizes differ", and section headings.
- Folders left out (a "Leave out" row under Locations in Refine) are left out of every search. `appdata` is there to start with. The footer says how many files that hides.
- **Locations** in Refine are rows, like the rows above them: "Search in" or "Leave out", a folder, and "and its subfolders" or "this folder only". Add as many of each as you like with + and −. With no folder to search in, everywhere is searched. Click a row's box and it opens on the places to start from (the NAS and this Mac); take one and it shows the folders inside, and so on down, with typing narrowing the level you are on. ↓ and ↑ move, and Return or Tab takes a folder. In a "Leave out" row you can also type a bare name, such as `appdata`, to leave out every folder called that. Folders to leave out hold for every search, the small menu's too; folders to search in belong to the Refine panel and go with "Clear all". Folders on the NAS come from the index, so they are offered even when it is not connected.
- **Limit** in Refine keeps only so many results: pick a number and two more choices appear, as in "100 most recently modified". With no limit everything that matches is shown, in the order of the column you sort by.
- The larger view opens at the size and place you left it.
- Drag results out to copy them to another app or folder.
- Uncrate lives in the menu bar, and shows a Dock icon only while the larger view is open. Opening the app from Finder, Spotlight or Launchpad brings up the larger view; closing it or going back to the small menu takes the Dock icon away again. When macOS opens it at login ("Open at login" in Settings), it waits in the menu bar with no window, and the menu bar icon opens the small menu.
- The larger view is a normal Mac window, with the Mac's own red, yellow and green buttons at the start of its search bar: red closes the window (Uncrate stays in the menu bar), yellow minimises it to the Dock, and green goes full screen or tiles it. Drag the grip in the bottom-right corner to resize.
- **Settings** is a page in the larger view, opened from the icon at the foot of the rail, with ⌘, or from the menu bar icon's right-click menu. Everything is in view in four groups: NAS, Connection, Diskover and App. Save keeps the changes; Discard puts them back. The small menu has no settings.
- Right-click the menu bar icon for Settings and Quit.
- The icon's file is solid while the NAS is connected and an outline when it isn't.

## Where results come from

- **NAS:** the last Diskover index. Works even when the NAS isn't connected.
- **This Mac:** Spotlight, without system files. At least one word has to be in the file name itself. Folder sizes aren't shown.
- Up to 500 files are shown from each place. They're sorted first, so "biggest first" does show the biggest.
- The footer of the larger view says when Diskover last finished indexing, and if it is indexing now. Hold the pointer over it for each indexed folder.
- Quick Look plays most music and MP4 or MOV video. For other files macOS draws a picture, usually of the first page. Files on the NAS need it to be connected.
- "Compare copies" is in the right-click menu when files share a name and size. It reads them in full to see if they're identical.

## Connecting

- The light is green on LAN or Wi-Fi, blue on Thunderbolt, grey when the NAS is not connected, and amber while Uncrate is working. Hold the pointer over it to read the connection.
- Click the light at the foot of the rail for the connection menu: Connect or Disconnect, Health check, Speed test and Repair connection. Connect uses LAN or Wi-Fi. If you add a Thunderbolt address, the menu can switch to it. Unraid doesn't do networking over Thunderbolt by itself: the [Thunderbolt Net](https://github.com/ibigsnet/ThunderboltNet) plugin adds it, and gives the server the address to put in Settings.
- Results from whichever place answers first show straight away, and the other place fills in after. The small menu fetches only its top matches, so "See all" gives the number that matched.
- **The Index page**: the icon just above Settings on the rail opens a dashboard for the Diskover index. It shows when the NAS was last indexed and the crawl time, how many files and folders are indexed and their total size, what indexing needs (Elasticsearch answering, access to the NAS, the Diskover container running, the folder indexed) and recent indexing. "Index now" starts Diskover indexing and shows its progress, and "Stop indexing" stops it. A dot on the icon means indexing is running or the index needs attention.
  - **Indexing log**: while indexing started from Uncrate runs, the line under the progress bar is the latest thing Diskover said. "Show log" opens its last 300 lines and "Copy" copies them; the log stays until the next time. Indexing started elsewhere, such as from Diskover's own page, shows progress but no log.
  - Indexing rebuilds the index, so until it finishes searches of the NAS miss files, and indexing stopped part-way leaves the index incomplete until it runs to the end.
  - Starting and stopping indexing is done over SSH. "Set up access" does this once: Uncrate makes a key of its own (`~/.ssh/uncrate_ed25519`) and opens Terminal to copy it to the NAS, where you type the NAS password. Uncrate never sees the password. SSH must be turned on for the NAS.
- Health check ends with how long the last search took on the NAS and on this Mac.
- The window is frosted glass. If you turn on Reduce transparency in macOS, it is solid.
- Connecting doesn't normally need a password. macOS asks once if an old administrator-made folder is in the way, or if the usual way fails. Uncrate never sees the password.
- This relies on `insecure` being in the share's NFS rule, which lets an ordinary user connect.
- Disconnecting stops if something is using the NAS. Repair forces it.
- The speed test writes a temporary 512 MB file to the NAS and deletes it.

## Layout

- `core/`: search, matching, finding the NAS and connecting. Test it with `cargo test -p uncrate-core`
- `app/`: menu bar, shortcut, Finder and drag support (Tauri)
- `ui/`: the interface

Settings are in `~/Library/Application Support/com.antvincent.uncrate/settings.json`. The Unraid look uses the Blinker font (licence in `ui/fonts`).

## Credits

Designed and directed by [Ant Vincent](https://github.com/VinneyUK). The code was written with [Claude](https://claude.ai), Anthropic's AI model, which is credited as a co-author on the commits.

## Licence

[MIT](LICENSE). The Blinker font has its own licence, in `ui/fonts`.

Uncrate isn't made by or connected with Unraid, Lime Technology or Diskover Data.
