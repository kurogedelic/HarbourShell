# Harbour Shell

**A small, whole computer for the M5Stack Cardputer Zero.** A desk, files, settings and a toolbox
of apps, drawn in 1-bit dots for its 320 × 170 screen and run from its keyboard.

[日本語](README.ja.md)

- **Make things:** Paint, Text Editor, Sheet, Calendar, Calculator, Graph, Voice Memo, Camera, with
  Japanese input.
- **Look at what is around you:** your Wi-Fi, the devices on your LAN, Bluetooth, and the hardware
  in your hand. Point a remote at it and it names the button (`Mitsubishi AC  on  dry  24°C`); plug
  a Grove Unit in and it says which chip answered. Interceptor only listens and looks;
  it is a tool for your own network and your own devices.
- **Sound and MIDI:** a tone generator, a level meter with spectrum, a tuner with a strobe band, and
  a MIDI app that plays notes from the keyboard and sends and records SysEx.
- **Play:** open a `.love` or `.nes` file of your own from Files. Harbour offers what it needs the
  first time, then runs it in a window.
- **Learn it as you go:** stop for a moment and the keys you can press slide in at the bottom.

**[Try it in your browser](https://kurogedelic.github.io/HarbourShell/)**: the desk with Paint, Calendar, Sheet, Text Editor, Files and more. Add [`?size=320x170`](https://kurogedelic.github.io/HarbourShell/?size=320x170) to see the Cardputer Zero's own screen. Apps that need the network, a terminal or a camera stay on the device.

<p><img src="docs/screenshots/gif/tuner.gif" width="640" alt="Tuner: the note, a needle that slides into tune, and the strobe band"></p>

<p><img src="docs/screenshots/gif/midi.gif" width="320" alt="MIDI Play: a short tune on the letter keys"> <img src="docs/screenshots/gif/capture.gif" width="320" alt="Capture: this device's connections and open ports"></p>

<p><img src="docs/screenshots/home.png" width="320" alt="Home"> <img src="docs/screenshots/settings.png" width="320" alt="Settings"></p>
<p><img src="docs/screenshots/radio.png" width="320" alt="Radio"> <img src="docs/screenshots/infoscope.png" width="320" alt="Infoscope"></p>
<p><img src="docs/screenshots/worldclock.png" width="320" alt="World Clock"> <img src="docs/screenshots/lock.png" width="320" alt="Lock screen"></p>
<p><img src="docs/screenshots/audio.png" width="320" alt="Devices: Audio"> <img src="docs/screenshots/camera.png" width="320" alt="Camera"></p>
<p><img src="docs/screenshots/interceptor.png" width="320" alt="Interceptor"> <img src="docs/screenshots/calculator.png" width="320" alt="Calculator"></p>

## Install

On the Cardputer Zero:

```sh
curl -fsSL https://raw.githubusercontent.com/kurogedelic/HarbourShell/main/install.sh | sh
```

Back to the official launcher at any time: `harbourctl official`. The official launcher is never
removed; Settings > System > "Open Harbour at startup" chooses which one opens when you switch on.

## More

- [Wiki](https://github.com/kurogedelic/HarbourShell/wiki): keys, apps, settings, Japanese input, troubleshooting
- [Guide with pictures](docs/GUIDE.md) ([日本語](docs/GUIDE.ja.md)): keys, Settings, Japanese input, Sheet, Interceptor, Devices, MIDI
- [Building from source](docs/HARBOUR-SHELL.md)
- [Add your remote or your Unit](docs/CONTRIBUTING-DATA.md): the IR and I2C tables anyone can add to

## License

Code: MPL-2.0. Fonts and other third-party parts keep their own licences: see [NOTICE](NOTICE) and [THIRD_PARTY.md](THIRD_PARTY.md).
