# Harbour Shell: a short guide

A tour of Harbour Shell on the M5Stack Cardputer Zero. For the full list of apps and settings see [HARBOUR-SHELL.md](HARBOUR-SHELL.md); the Japanese version of this guide is [GUIDE.ja.md](GUIDE.ja.md).

## 1. Get going

Install it with the one-liner from the README, then:

```sh
harbourctl try        # run Harbour now; the next boot still uses the official launcher
harbourctl official   # back to the official launcher
harbourctl enable     # Harbour at boot (undo: harbourctl disable)
```

The same switch is in Harbour itself: Settings > System > "Open Harbour at startup". It asks
before turning on, and turning it off brings the official launcher back at the next start. The
official launcher is never removed; if Harbour fails at startup, the official launcher starts. From
ssh: `systemctl --user disable harbour-shell; systemctl --user enable APPLaunch`.

## 2. Keys you need

| Key | What it does |
|---|---|
| Arrow keys, or **F / X / Z / C** | Up / Down / Left / Right (F, X, Z, C are the arrows on the Cardputer's key layer) |
| **J / K** | Make the chosen value smaller / bigger (hold for bigger steps) |
| **N** | Next item (**Shift + N**: the previous one) |
| **Return** | Open, choose, confirm |
| **Esc** | Back one step. In an app on the home screen: leave the app |
| **Tab** | Switch the home screen between the icon grid and the list |
| **Menu key** | The app's menu (the same actions as the shortcuts) |

Symbol keys need **SYM** on this keyboard, so every control has a letter key too. The symbol keys still work.

<p><img src="screenshots/guide/en-home-home.png" width="320" alt="Home"> <img src="screenshots/guide/en-list-list.png" width="320" alt="Home as a list"></p>

Home is a grid of apps; **Tab** turns it into a list. Move with the arrows, open with Return.

<p><img src="screenshots/guide/en-home-menu.png" width="320" alt="The menu"></p>

The menu key opens the menu of whatever you are in: Home, an app, a dialog.

## 3. Settings

Open **Settings** from Home. The list on the left is the sections; the section that is selected shows a **▶**, which means *press Right to go in*. **Esc** or Left comes back to the list.

<p><img src="screenshots/guide/en-settings-sidebar.png" width="320" alt="Settings sidebar"> <img src="screenshots/guide/en-settings-inside.png" width="320" alt="Inside Display"></p>

Useful rows:

- **Display > Language**: English or 日本語.
- **Display > Screen off / Sleep**: after the idle time the screen goes dark. *Backlight off* turns the backlight itself off (any key wakes it); *Black screen* only paints black.
- **Lock**: lock screen style, auto lock, date, battery, and the *update notice* (shown when a newer Harbour Shell is out).
- **Network**: Wi-Fi, Airplane mode, SSID, IP, DNS, router.
- **Devices**: power for the Grove and Cap connectors.

## 4. Typing Japanese

Press **Ctrl + Space** to turn the Japanese input on or off. The mark in the top bar shows the mode (**あ** is hiragana, **A** is direct typing).

<p><img src="screenshots/guide/en-ime-compose.png" width="320" alt="Typing にほんご"></p>

1. Type in romaji: `nihongo` becomes にほんご (underlined while you are still typing).
2. **Space** shows the conversion candidates; Space again goes to the next one.
3. **Return** or a number key (**1**-**5**) commits the candidate. **Esc** cancels the conversion.
4. **Shift + Ctrl + Space** cycles あ → ア → ｱ → Ａ. F6-F10 turn the text into hiragana, katakana, half-width katakana, full-width or half-width letters.

Kanji need the dictionary. In Settings > Display, *Japanese dictionary* installs it (it is downloaded only when you ask). Without it you can still type kana. It works in every text field: Text Editor, Terminal, Sheet cells, the Agent, dialogs.

## 5. Sheet

A small spreadsheet. Move with the arrows; **Return** (or **F2**) edits a cell; start typing a number or `=` to edit at once. Japanese text typed on a selected cell starts the edit too. Formulas such as `=A1+A2` and functions over ranges work. **Ctrl + S** saves (CSV).

<p><img src="screenshots/guide/en-sheet-sheet.png" width="320" alt="Sheet"></p>

## 6. Interceptor: the network side

Interceptor looks at the wireless and network side. It only **observes**: it does not capture other people's traffic. It opens on four tools: **Network** (ETH, LAN, Ping, Link), **Wireless** (Wi-Fi, BT, BLE, IR), **Signals** (OSC) and **Capture** (this device's own connections and open ports). Choose one with Left / Right and press Return (or press its number, 1-4). A tool opens on its tabs, the chosen one drawn solid: Left / Right or a number choose a tab, and Return (or Down) goes into it. Inside, the page has the keys and **Tab** moves to the next tab. **Esc** steps back out: from the page to the tabs, from the tabs to the tools. Next time the app opens in the tool and tab you used last. While something loads, a turning circle or a sliding bar shows instead of words. When something keeps going in a tool (a ping, a scan, a sensor log), the top screen says so on its last row: press Down, then Return, to go straight there.

The keys of the screen in front are always at its foot. They mean the same on every tab: **Return** does the tab's main thing, **N** goes to the next source (interface, port, bus, target), **R** scans again, **V** switches the view, **L** starts or stops logging, **P** pings a device, **Space** pauses the screen (nothing is lost meanwhile), **Del** clears what the tab shows. Help (Harbour menu) lists them all. Other apps show their keys the same way when you stop for a moment: the row slides up and goes away at the next key. Settings > Display > Key hints chooses "After a pause" (the default), "Always" or "Off" (which also gives Interceptor, Devices and MIDI their footer row back). A mark at the right end of the tabs tells what the tab is doing: two bars when paused, a dot while logging, a triangle while a run goes on. A double click on a row opens it, like Return. On any list, **/** finds a row as you type (Up / Down: the next match, Return keeps it, Esc goes back) and **S** saves the list as a CSV file in Documents.

**Return** on a Wi-Fi network, a Bluetooth or BLE device or a USB device opens its card, like a LAN device's: what is known on the left, what you can do on the right (channel load, connect / disconnect, open a USB serial device in Serial).

**Wi-Fi** lists the networks around you with signal, channel band and security. The one you are on is marked.

<p><img src="screenshots/guide/en-wifi-wifi.png" width="320" alt="Wi-Fi tab"></p>

**LAN** lists the devices on the network you are connected to, with names and makers where they can be found, the router and yourself marked, and a **NEW** flag for a device you have not seen before. The first time, it asks you to confirm that you scan only networks you own or manage (press Return).

<p><img src="screenshots/guide/en-lan-notice.png" width="320" alt="First use notice"> <img src="screenshots/guide/en-lan-lan.png" width="320" alt="LAN tab"></p>

- **Return** opens a device's card: what is known of it on the left, what you can do with it on the right. Choose with Up / Down and press Return:
  - **Check ports**: which ports are open. **N** picks which ports: a short list of common ones, 1-1024, or a range you type.
  - **Ping**: opens the Ping tab for the device, already running.
  - **Watch in Link**: logs the device's response time in the Link tab.
  - **Wake on LAN**: sends one wake-up packet to the device (the only thing sent to a device you did not ask to check).
  - **Name it**: a name of your own, kept for the next scans.
  - After Ping or Link, **Esc** comes back to the card.
- **P** pings the device from the list or the card.
- **R** scans again; **Esc** cancels a running scan.
- It only scans your own local network (private addresses), a few probes at a time. Public addresses and other networks are refused.

**Ping** measures the round trip to the router, the DNS server, 1.1.1.1, or a LAN device: count, loss, average, range, and a graph. **N** picks the target, **Return** starts it. **T** lets you type any address (a name such as `nas.local`, or an IP); Return pings it at once. The last five addresses you typed or pinged from LAN stay among the targets of **N** and in the menu.

<p><img src="screenshots/guide/en-lan-card.png" width="320" alt="A device card"></p>

<p><img src="screenshots/guide/en-ping-ping.png" width="320" alt="Ping tab"> <img src="screenshots/guide/en-ping-typing.png" width="320" alt="Typing an address"></p>

**Capture** shows this device's own connections. No packets are read. It has two tabs.

- **Conns** lists the connections: the other end (peer), the service, the program or systemd service behind it, and how busy it is. **Return** opens one. **P** pings the other end. **T** switches between TCP, UDP and all.
- **Open** lists the ports that listen, and who can reach each one: the network, the local link, or this device only.

<p><img src="screenshots/guide/en-capture-conns.png" width="320" alt="Capture: Conns"> <img src="screenshots/guide/en-capture-open.png" width="320" alt="Capture: Open"></p>

**Link** logs signal and response time (of the router, or of a device you watch) over a few minutes; **BT** and **BLE** list Bluetooth devices with their maker.

**IR** reads the remote you point at the receiver: NEC, Samsung, Sony, Philips RC5 / RC6 and Panasonic codes, and names the button from a table of about 50,000 codes (Flipper-IRDB), for example "Power  LG TV". An air conditioner's frame says its state ("Mitsubishi AC  on  dry  24°C  fan 2"). "IR: update the tables (internet)" in the menu fetches newer tables from Harbour's repository, only when you choose it; "IR: back to the built-in tables" undoes it. A remote it does not name? See [Add your remote](CONTRIBUTING-DATA.md).

## 7. Devices: the wired side

The **Devices** app (icon: a bundle of cables) shows what is plugged in or wired to the Cardputer. It works like Interceptor, with four tools: **Devices** (a tree of devices by category, USB), **Ports** (Serial, I2C, GPIO, 1-Wire, Grove), **Sensors** (a sensor log saved as a CSV with **L**; **G** opens it in Graph) and **Audio** (sound, below).

<p><img src="screenshots/guide/en-devices-devices.png" width="320" alt="Devices"></p>

**I2C** names what may answer at each address, M5 Units first ("ENV III / ENV IV Unit +1"); **Return** shows every candidate. On **I2C** and **1-Wire**, **L** on a device starts logging it in Sensor; an ENV Unit's SHT sensor is logged as a temperature (°C), a CO2 Unit's SCD4x as CO2 (ppm) and a BMP280 / BME280 (ENV II / IV, BPS Unit) as pressure (hPa). Esc comes back.

Some tabs need a package (`i2c-tools`, `gpiod`); the app offers to install it and asks for your password when apt needs it.

**Audio** has four tabs. **Return** or **Down** goes in; **Tab** moves to the next tab.

- **Tone** is a tone generator. Waves: Sine, Saw, Pulse, Noise, Pink and Sweep. **Up / Down** choose a row, **J / K** change it, **N** picks the next wave, **E** runs a sweep, **Return** plays or stops.
- **Input** shows the level, the waveform, the spectrum and the pitch of the sound coming in. **N** picks the next input.
- **Tuner** shows the note in big letters. A needle shows how far off it is, from -50 to +50 cents. When the note is in tune, the strobe band stands still. **J / K** set A4 from 415 to 466 Hz; **A** goes back to 440 Hz.
- **Cards** lists the sound cards.

<p><img src="screenshots/guide/en-audio-tone.png" width="320" alt="Audio: Tone"> <img src="screenshots/guide/en-audio-tuner.png" width="320" alt="Audio: Tuner"></p>

## 8. MIDI

MIDI is an app of its own, **MIDI**. It opens on its tab strip, like Devices, and has four tabs.

- **Listen** shows the incoming messages.
- **Play** sends notes from the keyboard. Press **Return** to play with the keys: two octaves lie on the letter rows. **Up / Down** choose a row (channel, velocity, program, controller, bend), **J / K** change it, and **N** picks the destination. **Backspace**, **Esc** and leaving the page send all notes off.
- **Connect** lists the ALSA MIDI ports.
- **Library** lists the SysEx files in Documents/SysEx. **Return** sends one. **L** starts and stops recording the dumps that come in. **I** asks an instrument who it is (identity request). **N** picks the destination.

<p><img src="screenshots/guide/en-midi-play.png" width="320" alt="MIDI: Play"></p>

## 9. Lock screen

The device locks after the time you set. The lock screen shows the clock, the date, the battery and, if there is a newer release, a small update notice. Any key wakes the screen.

<p><img src="screenshots/guide/en-lock-lock.png" width="320" alt="Lock screen"></p>

## 10. Games

Open a game file of your own in Files. Harbour runs on Linux (the Cardputer Zero and Harbour Desktop
on Linux); on a Mac these files do not run.

| File | What it needs | How it is installed |
|---|---|---|
| `.love` (LÖVE) | the Debian package `love` | asks for your password |
| `.nes` | a small emulator core | no password; kept in your home folder |

Enter on the install card, and the game starts when it is done. A `.love` file is a program that can
read and change your files, so Harbour asks before running it.

**Hold Esc** to leave a game; a short press goes to the game. For `.nes`: arrows or WASD move,
X / L is A, Z / K is B, Enter is Start, Space is Select. The keys show for a few seconds at the
start, with a note if the sound is off.

## 11. Updating

Settings > System checks for a new version. To update by hand run the install one-liner again, or install the `.deb` from the [releases page](https://github.com/kurogedelic/HarbourShell/releases).

Found a problem? Open an issue: <https://github.com/kurogedelic/HarbourShell/issues>
