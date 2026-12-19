# Changelog

Every change to soup that you would notice, newest first.

soup uses [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).
Versions are `MAJOR.MINOR.PATCH`:

- **MAJOR** goes up when the command line stops working as it did: a
  subcommand or option is removed or renamed, or what `soup develop` prints
  on stdout or how it exits changes. ream's soup plugin relies on these.
- **MINOR** goes up for new features that keep it working, and for changes
  to how the stocks look.
- **PATCH** goes up for fixes.

Until 1.0.0 anything may still change, but breaking changes are listed here
under **Changed**. The version lives in `Cargo.toml` alone, and
`soup --version` prints it. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.11.0] - 2026-12-19

### Changed

- Development is progressive: a crystal that has started to develop forms
  more dye the longer the film is in the developer. `--push` and `--pull`
  now change contrast as well as speed, where before a two-stop push raised
  contrast by under 2%. A black-and-white film gains about 40% in contrast
  for each stop of push, which is what the Tri-X and T-Max 100 sheets show
  for 45% longer in D-76.
- A colour negative's developer time grows by 15% for each stop of push, as
  Kodak's C-41 instructions say, in place of the 45% black and white keeps.
  A stop of push gives it about 14% more contrast.
- Inhibitors slow the growth of developing crystals, counted from the level
  of a large neutral patch. Edges and fine detail are crisper: sharpness
  now peaks 5% to 10% above 100% between 5 and 20 cycles/mm, as the sheets'
  curves do, and a saturated colour holds back the other layers a little
  more.
- The emulsions of the professional colour negatives (Portra, Vision3,
  CineStill, Fujifilm Pro, `sodium500t`, `meadow200`) and of every
  black-and-white stock are fitted to whole characteristic curves traced
  from the Portra 400, Vision3 500T, Tri-X and T-Max 100 sheets. Their
  curves have a shorter toe and stay straight for longer: Portra 400's
  shoulder moves from about five stops over middle grey to past seven.
  Within three stops of middle grey their negatives change by up to 0.06 in
  density, and by up to 0.14 five stops over.
- Sharpness is split in two. Light scattering in the emulsion now blurs the
  exposure, before development, and only the 2.5 µm blur of the scanner's
  or printer's optics is applied to the developed film. One blur did both
  before, so it softened the grain as much as the picture. Grain is now
  crisper: in a 16-megapixel print it is 1.3 to 1.6 times as strong from
  pixel to pixel. Its granularity through the sheets' 48 µm aperture is the
  same.
- A colour stock's scatter has long tails, where it was a Gaussian, because
  the Portra 400 and Vision3 500T sheets show modulation falling much more
  slowly at high frequencies than a Gaussian blur's. Black-and-white stocks
  keep a Gaussian, which is what the Tri-X sheet shows.
- The sharpness of `portra400`, `vision3-500t`, `cinestill800t`, `trix400`
  and `tmax100` is fitted to their sheets' whole MTF curves, where it came
  from the one frequency at which the green curve crosses 50%. Vision3 500T
  and Tri-X are a little softer than they were and T-Max 100 is sharper.
- Each layer of `portra400`, `vision3-500t` and `cinestill800t` has its own
  sharpness, as on their sheets: Portra 400's red layer is softer than its
  green and blue, and Vision3 500T's blue layer is softer than its red and
  green. Other colour stocks keep one sharpness for all three layers.
- `vision3-500t` and `cinestill800t` are calibrated to ISO 800, where the
  Vision3 500T sheet's curves put its speed point, in place of 500. At the
  same exposure index their negatives are about 0.12 denser, with more
  shadow detail.
- Every stock is recalibrated. The consumer colour negatives (Gold,
  UltraMax, Ektar, Fujicolor, Superia) keep their emulsions, and standard
  development of a large neutral patch gives them the density it did before
  to within 0.01 for three stops either side of middle grey. `phoenix200`
  is up to 0.11 thinner in the highlights.

### Fixed

- A stock's characteristic curve no longer rises in small steps. The chance
  of a crystal developing was worked out one way below 12 expected photons
  and another above, and jumped by about 4% between them.

### Added

- `soup fit --stock <name>` fits the emulsions a stock shares with others of
  its kind to the characteristic curves traced from their sheets, and prints
  them as Rust source for `src/datasheets.rs`.
- `soup validate` scores the model against the curves in manufacturers'
  data sheets, beyond the three numbers per layer that calibration fits:
  whole characteristic curves, granularity at every density, sharpness
  (MTF) at every frequency and, for black and white, contrast against
  development time. `--stock` picks stocks and `--detail` prints every
  point. Curves are compared at equal exposure in lux-seconds, with stops
  counted from a metered middle grey, and sharpness is the film's alone,
  without the scanner's blur. Reference curves are traced for
  `vision3-500t`, `portra400`, `trix400` and `tmax100`.

## [0.10.0] - 2026-12-18

### Changed

- The editor is restyled in the manner of Mac OS 9's Platinum appearance,
  in place of the dark look: light grey raised faces, Geneva type, outlined
  push buttons, boxed pop-up menus, sliders with pointed thumbs, checkboxes
  whose tick reaches past the box, value boxes sunk into the panel, section
  bands striped like a title bar, and the histogram in a white well.

## [0.9.0] - 2026-12-18

### Added

- `soup edit` zooms: pinch, `⌘=` and `⌘-`, `⌘0` for the whole picture,
  `⌘1` or a double-click for actual pixels. Zoomed past the preview, it
  develops the photo at full size and shows that.
- **Picture Full Screen** in `soup edit` (`⌘F`, or `F` on the picture)
  shows the full-size print alone, filling the screen. `Esc` leaves it.
- Cropping to an aspect ratio: `--crop 4:5` for `soup develop` and `soup
  edit`. In the editor, a **Crop** section with common shapes and a free
  one, and a rectangle on the whole frame (**Adjust crop**, `⌘R`) that is
  moved and resized by dragging. Clips render at the crop's size.
- A histogram of the print at the top of the editor's panel.

### Changed

- The editor is restyled in the manner of Lightroom Classic's Develop
  panel: dark greys, sections that fold away, one-line sliders with a small
  pointer (Warmth and Tint shaded with their colours), grey checkboxes, flat
  buttons, and a dark strip under the picture.

## [0.8.0] - 2026-12-18

### Added

- `soup curve --plot` draws a stock's characteristic curves as a chart in
  the terminal, each layer in its colour.

## [0.7.2] - 2026-12-18

### Fixed

- Photos ignore `--weave` and `--flicker`. Given them, `soup edit` moved and
  brightened a photo's preview, though the saved print was neither.

## [0.7.1] - 2026-12-18

### Changed

- Clips on small frames develop only as finely as the film and scanner
  resolve, then scale up to the clip's size: on a 4K clip, Super 8 renders
  about three times as fast and Super 16 one and a half times, with the
  same grain. Weave moves frames with a cubic instead of a straight-line
  blend, so a frame moved half a pixel stays as sharp as any other.

## [0.7.0] - 2026-12-18

### Added

- `--log flog` reads Fujifilm F-Log, the log of the X-T2, X-T3 and X-T4
  and other Fujifilm cameras before F-Log2.
- `--warmth` and `--tint` time a print's colour with the printer's red,
  green and blue lights, in printer points, as a lab's colour timer does;
  a scan shifts its channels as far. **Warmth** and **Tint** in
  `soup edit` do the same.

## [0.6.0] - 2026-12-18

### Added

- `--print film` prints onto cinema print film modelled on Kodak Vision
  Color Print Film 2383 and projects it with a xenon lamp: far more
  contrasty than paper, with deep blacks and dense colours. **Printed** in
  `soup edit` has it too.
- Clips weave and flicker, as film does in the camera and projector:
  `--weave` and `--flicker`, and **Gate weave** and **Flicker** in
  `soup edit`. Weave is set on the film, so Super 8 weaves more for its
  size than Super 35.
- `--from` and `--to` render part of a clip, and **Start here**, **End
  here** and **Whole clip** on `soup edit`'s timeline do the same. The
  part comes out as it does in a render of the whole clip, with its sound.

### Changed

- Clips print on film by default, and weave and flicker; photos still
  print on paper.
- `soup edit` resets sliders to a clip's defaults when editing a clip.

## [0.5.0] - 2026-12-18

### Added

- `soup edit` can show the negative instead of the print.
- `soup edit` can compare two edits side by side, each with its own name
  and settings. Clicking a picture shows its settings in the panel.
- soup develops video. `soup develop clip.mov` develops every frame on
  fresh crystals, prints them all at the exposure metered on one frame
  (`--meter-at`), and saves a ProRes 422 HQ movie in Rec.709 with the
  clip's sound copied across.
- `--log` reads log footage: Apple Log and Apple Log 2 (found in the file),
  Sony S-Log3, Panasonic V-Log, ARRI LogC3 and LogC4, Canon Log 3,
  Fujifilm F-Log2 and Nikon N-Log, each with its camera's gamut. Rec.709
  and HLG clips work as they are tagged.
- `soup edit clip.mov` shows a timeline to pick the frame to set the look
  on, and **Render** develops the whole clip in the background, with its
  progress, the time left and **Stop**.
- The **Format** menu and `--frame` know Super 8 (5.79 mm), Super 16
  (12.52 mm) and Super 35 (24.89 mm). Clips default to Super 35.

### Changed

- `soup edit` develops its preview on a thread of its own, so the window
  keeps responding while a slider moves, and skips to the newest setting
  when you move faster than it develops. Saves happen there too.
- `soup edit`'s settings panel is laid out again: sliders span the panel
  under their names, values can be typed, double-clicking a slider's name
  resets it, and the panel scrolls in a short window. New grain, Export…
  and Save copy sit in a bar along its bottom.
- Images are written under a hidden name and renamed into place, so a save
  cut short never leaves half a file.

### Removed

- soup.app and `macos/install-app.sh`, and with them soup as a Lightroom
  Classic external editor. They are kept on the `soup-app` branch.

## [0.4.0] - 2026-12-18

### Added

- **`soup edit`**, a window for developing one photo with every setting
  beside it. The print follows the settings as they change, and can be
  shown as on paper, with or without a paper border, and beside the photo
  as decoded. **Save a copy** develops it at full size beside the photo,
  and **Export…** saves it anywhere.
- **soup.app** (`macos/install-app.sh`), the editor as a Mac app that Finder
  and Lightroom Classic's **Edit In** can open photos with. **Save** replaces
  the file it was given, as an external editor does, and the app starts
  each photo from the settings last saved with.
- `soup view` shows prints without their paper border when `B` is pressed.

### Fixed

- JPEG, TIFF and PNG files are no longer read as RAW files. Core Image's RAW
  filter opens them too, so they lost their own white balance and were
  given the film's.

## [0.3.0] - 2026-12-18

A viewer that shows prints as they would look on paper.

### Added

- **`soup view`** shows prints in a window, matched to the screen. Paper
  white sits at the luminance real paper has under the print's light, on a
  grey mat, and the CAM16 colour appearance model carries each colour from
  the print's room to the screen's. It reads the screen's name and profile,
  and the luminance of an XDR screen's white; `--display-white`, `--room`
  and `--lux` say what it can't detect. The README's "Viewing" section
  explains it.
- **`soup develop --view`** opens the prints in the viewer once they are
  developed.
- **`--colour p3|srgb`** chooses the colour space of a paper print.
  `--colour srgb` saves prints as 0.2.0 did, for software that ignores
  colour profiles.
- **Prints record how they were made** in XMP metadata: the stock, `paper`
  or `scanner`, and for paper prints the light they are meant to be seen
  in.

### Changed

- **Paper prints are Display P3**, so the paper's deepest cyans and greens
  are no longer clipped. Every file soup saves now carries its colour
  profile; until now they had none and were taken to be sRGB.
  `--colour srgb` keeps the old colour space. ream 0.17.0
  and older read the P3 numbers as sRGB, so prints look slightly duller
  there; later versions convert them.

## [0.2.0] - 2026-12-17

The optical print: colour negatives printed onto colour paper, wavelength by
wavelength.

### Added

- **The print stage.** A colour negative is printed with 3200 K tungsten
  light onto simulated Kodak Endura paper and looked at under D50, in 10 nm
  steps from 380 to 730 nm. The negative's dyes and orange mask come from
  Kodak's Vision3 sheet and each stock's D-min, printing density from SMPTE
  RP 180, and the paper's dyes, sensitivity and curve from Endura's sheets.
  The README's "The print" section explains it.
- **`--print paper|scanner`** chooses between the print on paper (the
  default) and the lab-scanner inversion soup used before.

### Changed

- **Colour negatives print on paper by default**, so they look different
  from 0.1.0: the negative's contrast reaches the print in full, the paper's
  dyes shape the colour, and thin negatives print with grey shadows.
  `--print scanner` gives the 0.1.0 look. Black-and-white film is unchanged.
- The last line of `soup develop`'s report on stderr is labelled `print`
  instead of `scan`.

## [0.1.0] - 2026-12-17

The first version.

### Added

- **`soup develop`.** Develops RAW files (and any image macOS opens) on
  simulated film, one roll per call: exposure through each stock's spectral
  sensitivities, halation and developer inhibition on the Neural Engine,
  crystal-by-crystal development on the GPU, and a lab scanner's print.
  `--negative` also saves the negative as a 16-bit TIFF.
- **35 stocks**: 32 modelled on manufacturers' datasheets and three invented.
  `soup stocks` lists them.
- **`soup calibrate`** fits every stock's emulsions to its datasheet's speed,
  contrast and granularity.
- **`soup microscope`** magnifies the grain, crystal by crystal, and
  **`soup curve`** prints a stock's characteristic curve.

[Unreleased]: #unreleased
[0.11.0]: #0110---2026-12-19
[0.10.0]: #0100---2026-12-18
[0.9.0]: #090---2026-12-18
[0.8.0]: #080---2026-12-18
[0.7.2]: #072---2026-12-18
[0.7.1]: #071---2026-12-18
[0.7.0]: #070---2026-12-18
[0.6.0]: #060---2026-12-18
[0.5.0]: #050---2026-12-18
[0.4.0]: #040---2026-12-18
[0.3.0]: #030---2026-12-18
[0.2.0]: #020---2026-12-17
[0.1.0]: #010---2026-12-17
