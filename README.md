# soup

Develops photographs and video on simulated film, down to the silver halide
crystals.

soup reads a RAW file and simulates the whole process of a film camera: light
exposing three colour records of crystals, light bouncing off the film base
(halation), development in a developer that runs out locally, dye clouds, and
the negative printed onto colour paper, wavelength by wavelength. Grain, latitude, highlight roll-off and the
colour of the light are not presets. They come out of the process, and each of
its 32 real film stocks is calibrated to its manufacturer's published
datasheet.

It is a command-line program for Apple Silicon Macs. The crystals develop on the
GPU with Metal, and the halation and developer-diffusion stages run as Core ML
networks on the Neural Engine.

## Build

```bash
cargo build --release
```

or put `soup` on your PATH:

```bash
cargo install --path .
```

Nothing else is needed: no Xcode, no Python. soup writes its Core ML models
itself and compiles them with the Core ML that ships with macOS. Compiled
models are cached in `~/Library/Caches/soup/models`.

### Versions

soup follows [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html),
and [CHANGELOG.md](CHANGELOG.md) lists what changed in each version. The
version lives in `Cargo.toml` alone; `soup --version` prints it. To release,
add the changes under a new heading in the changelog, set `version` in
`Cargo.toml`, and run `cargo install --path .`.

## Use

```bash
soup develop R0011448.DNG
```

That writes `R0011448-portra400.jpg` beside the input and reports what ran
where:

```
R0011448.DNG on portra400 (4000x6000, RAW, seed 7)
  decode         0.66 s
  curves         0.00 s
  expose         0.05 s
  halation       0.05 s  (23 layers: 23 Neural Engine, 0 GPU, 0 CPU)
  inhibition     0.06 s  (3 layers: 3 Neural Engine, 0 GPU, 0 CPU)
  develop        1.83 s  (347.91 billion crystals)
  print          0.08 s  (frame metered -4.3 stops from grey; print corrected +2.5 stops)
```

Develop a roll in one go, so the Neural Engine models load once:

```bash
soup develop ~/photos/*.DNG -o ~/photos/developed
```

Other things to try:

```bash
soup stocks                                   # list the film stocks
soup develop in.dng --stock trix400           # black and white
soup develop in.dng --stock tmax3200 --push 2 # EI 3200, pushed as Kodak says
soup develop in.dng --exposure 1 --push 1     # overexpose a stop, push a stop
soup develop in.dng -o out.tif                # 16-bit TIFF
soup develop in.dng --negative                # also save the negative
soup develop in.dng --print scanner           # invert like a lab scanner instead
soup develop in.dng --print film              # print on cinema print film
soup develop in.dng --warmth 2 --tint -1      # time the print warmer and greener
soup develop in.dng --colour srgb             # save the print in sRGB, not Display P3
soup develop in.dng --view                    # open the print in the viewer
soup edit in.dng                              # change settings and watch the print
soup develop clip.mov                         # develop every frame of a clip
soup develop a7s.mp4 --log slog3              # Sony S-Log3 footage
soup view R0011448-portra400.jpg              # see a print as it looks on paper
soup microscope in.dng --at 0.5,0.3           # magnify the grain
soup curve --stock gold200 --push 2           # print a characteristic curve
soup curve --stock vision3-250d --plot        # draw it in the terminal
soup validate                                 # score the model against data sheets
soup fit --stock portra400                    # fit its emulsions to the sheets' curves
```

`soup develop --help` lists every option.

## The negative

`--negative` also saves the developed negative beside each print, as a 16-bit
TIFF named `<print>-negative.tif`. It shows the negative as it would look on a
light table: orange base and mask, inverted colours, with the grain, halation
and edge effects of the print. Bare base in the clearest channel is white, so
nothing clips. It works like a camera scan of real film, so you can invert it
yourself in Negative Lab Pro or similar software instead of using soup's print.

## The print

By default a colour negative is printed the way an enlarger or a minilab's
optical printer prints it, onto Kodak Endura colour paper, and the print is
looked at under D50. Everything in this stage is spectral, in 10 nm steps
from 380 to 730 nm:

1. The negative's three dyes and its orange mask give its density at each
   wavelength.
2. 3200 K tungsten light, through a heat-absorbing glass, passes through the
   negative. Each of the paper's three layers adds up what reaches it
   against its own spectral sensitivity.
3. The printer is balanced for the stock, as a lab sets up its filter pack,
   so the stock's middle grey prints as a neutral grey.
4. The paper's characteristic curve turns each layer's exposure into an
   amount of its dye. The paper's dye spectra give the print's reflectance,
   and the CIE observer under D50 turns that into Display P3, with the
   paper's white as white. P3 holds the paper's deepest cyans and greens,
   which sRGB would clip. The file carries the P3 profile, so every Mac app
   shows it right. `--colour srgb` saves it in sRGB instead, for software
   that ignores colour profiles.

So the paper's own dyes shape the colour, and the negative's contrast reaches
the print in full. Phoenix, at gamma 1.2, prints harsh and saturated, as
optical prints of it do. A thin negative prints with grey, muddy shadows,
because the lab lightens the print and the film's fog no longer reaches the
paper's black. Cameras keep RAW files a stop or two under where a film
shooter would expose a negative, so `--exposure 1` or `2` often prints
better, just as overexposing real negative film does.

`--print film` prints onto cinema print film instead, modelled on Kodak
Vision Color Print Film 2383, the stock most films were released on before
digital projection, and projects it with a xenon lamp. It works as the
paper print does, with the print film's own sensitivities, dyes and curve,
and light let through the print instead of reflected from it. Print film is
far more contrasty than paper: its black is about 4 density units down where
paper's is 2.4, and the steepest part of its curve rises about 4.4 in
density per decade of exposure, against paper's 2.8. The printer is set as
labs set it, so middle grey reaches Kodak's laboratory aim density, about
1.0. On the screen it is a tenth of the brightness of the clear film,
where a paper print's grey reflects 18% of the light paper white does. So a
film print looks darker and harder than a paper print, with deeper shadows
and denser colours, as a projected print does. This is the default for
clips.

`--print scanner` inverts the negative the way a lab scanner does instead:
it sets the black point on the film's fog, balances the channels and prints
through a paper-like curve. Black-and-white film prints the same way with
any setting.

A lab times a print's colour with the printer's red, green and blue lights,
in printer points of 0.025 log exposure each. More light through one makes
more of the opposite dye: more red light gives more cyan, more green more
magenta, more blue more yellow. `--warmth` and `--tint` move the lights
as a colour timer would:

- `--warmth 2` takes two points off the red light and adds two to the
  blue, for less cyan and more yellow: a warmer print. A negative number
  cools it.
- `--tint 1` adds a point to the green light, for more magenta. A negative
  number makes the print greener.

A point shows more on print film than on paper, because print film is
more contrasty: on film, two or three points warm an overcast day
noticeably and six turn it nearly sepia. The scanner shifts its channels
as far as a print would move. The lab's metering corrects only the
brightness, so timing survives it, and black-and-white film ignores both.

Where the data comes from:

| part | source |
|---|---|
| negative dyes | the separate spectral dye density curves on Kodak's Vision3 500T sheet (H-1-5219t), used for every stock |
| orange mask | ideal: each dye's unwanted absorption is cancelled by its coupler; the base's colour is each stock's published D-min |
| printing density | SMPTE RP 180, table 1, which sets the scale of each negative dye |
| paper dyes | Kodak Endura Premier (E-4070) |
| paper sensitivity and curve | Kodak Endura Metallic (E-4028), the only Endura sheet found that still publishes them |
| print film sensitivity, dyes and curve | Kodak Vision Color Print Film 2383 (H-1-2383); its three curves fitted with logistics, within 0.1 in density |
| print film grey | Kodak's laboratory aim density for 2383 |
| viewing | CIE D50 for paper and a 5,500 K black body for the projector's xenon lamp, with the CIE 1931 observer |

Two corrections stand in for what manufacturers build into a real negative.
Datasheets give the three layers different Status M contrasts so that the
paper, which sees the dyes differently, gets matched ones; one set of dye
curves can't carry that, so soup scales each dye until the paper sees the
same contrast in every layer at middle grey. Negatives also use their
inter-image effects to make up for the print dyes' unwanted absorptions; how
far is not published, and soup cancels the print's colour crosstalk fully at
middle grey. Without it a ColorChecker keeps about two-thirds of its chroma;
with it Portra keeps 85% and Ektar 90%.

## Viewing

A print file holds colour relative to paper white, as colour-managed files
do, so on a screen the paper glows like the screen's own white. A real print
doesn't: under 500 lux, the light ISO 3664 sets for judging prints, paper is
about 160 cd/m², and a screen is often far brighter. The light is D50, not the
screen's D65, and the room around a print is as bright as the print, where a
screen is often the brightest thing in its room.

`soup view` shows a print as it would look on paper:

```bash
soup view R0011448-portra400.jpg                        # one print
soup view developed/*.jpg                               # ← and → step through them
soup view print.jpg --display-white 300 --room dark      # say what soup can't detect
```

soup's paper prints record in their metadata (XMP, in soup's own namespace)
the stock, how they were printed, and the light they are meant to be seen in.
The viewer reads that and what macOS says about the screen:

- the screen's name and colour profile. macOS colour-manages the window
  through the profile.
- on Apple's XDR screens, the luminance of the screen's white. macOS gives a
  window that asks for HDR the headroom between the white and the panel's
  1600 cd/m² peak, so white is 1600 / headroom.

Then it shows paper white at the luminance real paper would have, if the
screen gets that bright, on a grey mat that stands for a wall in the same
room. CAM16, the colour appearance model in CIECAM16, works out how each
colour of the print looks in the print's room and finds the colour that
looks the same on the screen in its room. It keeps lightness, colourfulness
and hue. Lightness is relative to paper, so a dim or dark room around the
screen gets the extra contrast it needs. Colourfulness grows with luminance,
so a screen that can't reach the print's brightness gets more chroma to make
up. And the eye only partly adapts to D50, so paper looks a little warm, as
it does in a viewing booth.

In the window, `↑` and `↓` change the light on the print, `M` switches
between the print as on paper and as the file says, `B` turns the paper
border off and on, `←` and `→` step through the files, and `Esc` closes it.
The status line says what the viewer found and assumed. Images soup didn't
print on paper are shown as their colour profile says.

What soup can't detect: the brightness of screens other than XDR ones (it
assumes 160 cd/m², the white ISO 12646 recommends for comparing screens with
prints; `--display-white` says otherwise), True Tone, Night Shift, a
reference mode's white, and the room's light (`--room lit|dim|dark`; dim by
default).

## Editing

`soup edit` opens one photo in a window with every setting beside it, and
the print changes as you change them. **Save copy** (`⌘S`) develops the
photo at full size and saves the print beside it as `<photo>-<stock>.jpg`,
numbered if that is taken, and **Export…** (`⇧⌘E`) saves it wherever you
choose. You can save as many prints as you like; closing the window ends
`soup edit`.

```bash
soup edit R0011448.DNG
soup edit R0011448.DNG --stock gold200 --exposure 0.5   # start from these settings
soup develop R0011448.DNG --crop 4:5                    # crop to 4:5 from the middle
```

The preview is the photo scaled to 1600 pixels on its longer side and
developed in full, on a thread of its own, so the window keeps responding
while a slider moves. Each takes about a fifth of a second once the Neural
Engine's models are loaded (the first takes about half a second); if you
move faster, soup skips to the newest setting. The film is still the size
`--frame` says, so the grain in the preview looks as it will in the full
print scaled to the same size. The crystals stay the same while you edit, so
a change of setting doesn't also change the grain; **New grain** picks new
ones.

The editor is drawn in the manner of Mac OS 9's Platinum appearance: light
grey raised faces, black Geneva type, buttons with rounded outlines,
pop-up menus with their triangle in a box, and sliders with a pointed
thumb in a sunken groove. A histogram of the print sits in a well at the
top of the panel, and the settings are in sections whose bands are
striped like an old window's title bar. Click a section's band to fold it
away, as a window shade did, and again to open it. Each slider has its
name on its left and its value, in a white box, on its right; Warmth and
Tint are shaded with the colours they move the print towards. Click a
value to type one, and double-click a slider's name to put it back to
soup's default; the name's tooltip says what the value counts. The panel
scrolls if the window is too short for it.

Under **Preview**:

- **Show** picks the print or the negative. The negative is shown on a
  light table, as **Also save the negative** saves it.
- **Show as on paper** shows a paper print as `soup view` does, matched to
  the screen. Untick it to see the print as its file will hold it.
- **Paper border** puts a border of unprinted paper around a print shown as
  on paper.
- **Show the photo beside it** shows the photo as decoded, before the film,
  on the left.

To look closely, zoom in: pinch, or use **View** › **Zoom In** (`⌘=`),
**Zoom Out** (`⌘-`), **Whole Picture** (`⌘0`) and **Actual Pixels**
(`⌘1`), which shows one of the print's pixels on each of the screen's.
Double-click the picture to go between the whole picture and its actual
pixels. Drag a zoomed picture to move around it. Once you zoom past the
preview's pixels, soup develops the photo at its own size, as Save does,
and shows that print when it is ready, a few seconds later; until then the
preview is shown enlarged. The grain is then the print's own, not averaged
into the preview's coarser pixels.

**Picture Full Screen** (`⌘F`, or `F` once you have clicked the picture)
shows the picture alone, filling the screen, developed at its own size.
`Esc` or `F` brings the panel back.

Under **Crop**, pick a **Shape**: the whole frame, **Free** for any shape,
or 3:2, 4:3, 5:4, 1:1, 16:9, 1.85:1 or 2.39:1. A listed shape's long side
lies along the frame's; tick **Turn the crop** to lay it across, for 4:5
from a landscape photo. Picking a shape, or **Adjust crop** (`⌘R`, or `R`
once you have clicked the picture), shows the whole frame with the crop
as a rectangle on it and the rest dimmed, with lines at its thirds. Drag
inside the rectangle to move it, and its corners or edges to resize it; a
listed shape keeps its shape, and dragging the whole frame's edges makes a
Free crop. **Done**, `Return` or `R` shows the cropped print again. The
whole frame is still developed, so halation and the lab's metering see all
of it; the print and its negative are cut when they are shown and saved. `--crop 4:5` starts the editor with a crop,
and crops what `soup develop` saves, from the middle of the frame. A clip is
rendered at the crop's size.

To compare two edits, tick **Compare two edits** at the top of the panel.
The window then shows two edits side by side, A on the left and B on the
right, both starting from the settings you had. Click a picture to select
it: it gets a ring in your accent colour, and the panel shows and changes
its settings, so each edit has its own. Click the name under a picture to
rename it. Save and Export save the selected edit. Untick **Compare two
edits** to carry on with the selected edit alone.

Prints are paper prints in Display P3 or sRGB, or scans, as the settings
say, with the same metadata as `soup develop` gives. **File format** and
**Also save the negative** (`--format` and `--negative`) set how they are
saved. Each saved path is printed on stdout.

## Stocks

`soup stocks` lists them all. Names ignore case and punctuation, so
`--stock "Portra 400"` works.

| family | stocks |
|---|---|
| Kodak colour negative | `portra160`, `portra400` (the default), `portra800`, `ektar100`, `gold200`, `ultramax400` |
| Kodak Vision3 motion picture | `vision3-50d`, `vision3-250d`, `vision3-200t`, `vision3-500t` |
| CineStill (Vision3 without rem-jet, so red halation) | `cinestill50d`, `cinestill400d`, `cinestill800t` |
| Fujifilm colour negative | `c200`, `superia400`, `pro160ns`, `pro400h`, `superia1600` |
| Harman | `phoenix200` |
| Kodak black and white | `trix400`, `tmax100`, `tmax400`, `tmax3200`, `doublex` |
| Ilford black and white | `hp5`, `fp4`, `panf50`, `delta100`, `delta400`, `delta3200` |
| Foma black and white | `fomapan100`, `fomapan400` |
| soup's own invented stocks | `sodium500t`, `meadow200`, `slate400` |

Each stock is a datasheet in `src/datasheets.rs`, with a comment naming the
manufacturer's sheet it comes from and saying which numbers are estimates.
The names are the manufacturers' trademarks; these are simulations modelled on
their published data, not the films. What comes from where:

- **Speed** (ISO), and the exposure index the camera meters for where they
  differ. CineStill rates Vision3 500T at 800; Kodak and Ilford sell their ISO
  800–1000 films for EI 3200.
- **Contrast** of each layer, read from the sheets' characteristic curves.
- **Granularity**: diffuse RMS granularity at density 1.0 through a 48 µm
  aperture, as Kodak (Vision3, black and white) and Fujifilm publish it.
  Kodak's still colour films publish only a Print Grain Index, and Ilford
  publishes nothing, so those values are estimates ranked against films that
  do.
- **Spectral sensitivity** of each layer, from the sheets' curves, including the
  negative red-record lobe of Fujifilm's fourth, cyan-sensitive layer.
- **Sharpness** from the published MTF; **halation** from the base (rem-jet,
  anti-halation layer, or none for CineStill and Phoenix); the **orange mask**
  from the published minimum densities.

Saturation from inter-image effects is described only in words on the sheets
(Ektar "very high saturation", Portra "natural skin"), so it comes in three
estimated strengths.

Your Lightroom presets were a useful cross-check on direction: they mute
greens and push reds toward orange on Portra, and rank grain in roughly the
same order the datasheets do.

### Calibration

soup doesn't draw any of those curves. `soup calibrate` develops test patches
of each stock and measures them the way a film lab would: the ISO 5800 (colour)
or ISO 6 (black and white) speed point, the slope of the curve, and RMS
granularity. It then scales crystal size (speed), dye per crystal (contrast)
and crystal count (grain) until the measurements match the datasheet, and
writes the result to `src/calibrated.rs`. Every stock lands within about 1%.
A test fails if a datasheet or the film model changes without recalibrating.

To add a stock, add a `Datasheet` to `src/datasheets.rs` and the `ALL` list,
then:

```bash
cargo run --release -- calibrate > src/calibrated.rs.new && mv src/calibrated.rs.new src/calibrated.rs
cargo install --path .
```

### Validation

Calibration makes a stock agree with three numbers from its sheet. `soup
validate` checks everything else the sheet plots, for the four stocks whose
plots have been traced into `src/reference.rs`: `vision3-500t`, `portra400`,
`trix400` and `tmax100`. It measures the model the way each plot was made and
prints how far apart the two are:

- **Characteristic curves**, from the toe to the shoulder, as density above
  unexposed film. Each curve also gets the exposure shift that fits it best,
  which separates a difference in speed from a difference in shape. The
  black-and-white sheets plot a curve for each of several times in D-76, so
  those also score pushing and pulling, with the average gradient (G-bar) of
  the sheet and the model at each time.
- **Granularity** at every density (Vision3 500T only; the other sheets give
  one figure, which calibration already matches).
- **Sharpness**: the modulation transfer function, from a sinusoidal pattern
  taken through scattering in the emulsion, halation and development. The
  scanner's blur is left out, because a sheet's curve is the film's alone.

```bash
soup validate                          # the scoreboard
soup validate --stock trix400 --detail # every point: sheet, model, error
```

Curves are compared at equal exposure in lux-seconds, and stops are counted
from the exposure a metered middle grey gives the film: 8.125 lux-seconds over
the exposure index, as `soup calibrate` assumes. Kodak's colour sheets count
stops from an exposure they mark as normal, which is more than that: 0.84
stops more on the Portra 400 sheet and about a stop more on the Vision3 500T
sheet. A black-and-white sheet's development times are matched to the
model's by contrast: the model's standard development is the time at which
the sheet's film has the model's average gradient.

What the scoreboard shows:

- Characteristic curves follow the sheets from the toe to the shoulder.
  Portra 400's red and green layers and all three of Vision3 500T's are
  within 0.035 RMS over the 13 to 16 stops the sheets plot. Before the
  emulsions were fitted to these curves (see below) they were 0.06 to 0.16
  out, with a toe that was too long and a shoulder that came too early.
- Portra 400's blue layer is 0.12 out. On the sheet it is 0.7 stops faster
  than the other two, and calibration gives every layer the same speed.
  Moved by that much, its curve is within 0.02.
- Contrast follows development time. Tri-X goes from a G-bar of 0.46 at 6
  minutes to 0.79 at 12, and the model from 0.44 to 0.78; T-Max 100 from
  0.54 at 6 minutes to 0.87 at 10, and the model from 0.55 to 0.84. The
  rate at which a developing crystal forms dye was chosen to fit these two
  sheets, so they show how well one rate serves both films, not how well it
  would predict a third. Before development was progressive the model
  stayed at 0.57 at every time.
- Grain is too fine in the shadows. Real Vision3 500T is grainiest just
  above the toe and unexposed film is grainy too; the model's granularity
  rises with density and is 55% to 75% low below a density of 0.25.
- Sharpness follows the sheets on the four traced stocks, whose scatter
  was fitted to them layer by layer. Seven of the eight layers are within
  3.5 points on average, from 3 or 5 cycles/mm to the 70 to 125 their
  sheets reach. T-Max 100 records 66% at 100 cycles/mm where the sheet has
  64%. The lift over 100% that development effects give real film at 5 to
  20 cycles/mm is there too: Tri-X peaks at 111% on the sheet and 110% in
  the model.
- Portra 400's blue layer is 5 points out, because its lift is too small:
  the sheet's curve reaches 118% and the model's 107%.

### Fitting the emulsions

Calibration scales the emulsions a stock's datasheet names; it doesn't
change how far apart in speed they are, how even their crystals are in size
or how much dye each can form, and those decide the curve's shape away from
middle grey. Stocks of one kind share a set of emulsions, and `soup fit`
fits a set to the traced curves of the stocks that use it:

```bash
soup fit --stock portra400 # prints the emulsions as Rust source
```

It prints the fitted set for `src/datasheets.rs`; paste it in and run `soup
calibrate`. Every candidate set is calibrated before it is scored, and
scored on shape alone: each curve is compared with the sheet's with the two
moved to reach their speed point at the same exposure, since calibration
sets the speed. Three sets have been fitted:

| emulsions | fitted to | used by |
|---|---|---|
| colour negative | `portra400`, `vision3-500t` | Portra, Vision3, CineStill, Fujifilm Pro, `sodium500t`, `meadow200` |
| cubic silver | `trix400` | Tri-X, Double-X, HP5, FP4, Pan F, Fomapan, `slate400` |
| tabular silver | `tmax100` | T-Max, Delta |

A stock that shares a fitted set gets its curve shape from another film's
sheet, scaled to its own speed and contrast. The consumer colour negatives
(Gold, UltraMax, Ektar, Fujicolor, Superia) and `phoenix200` use two sets
that no traced stock uses, and those are still set by hand.

To add a stock, trace its sheet's plots into a `Reference` in
`src/reference.rs` and add it to `ALL`, then fit the emulsions it uses
again.

A RAW file is decoded with the stock's white balance, because film has no
white-balance setting. Daylight scenes on `cinestill800t` come out blue and
tungsten-lit rooms on `portra400` come out amber, as they would on film.
`--white as-shot` keeps the camera's balance instead.

## How it works

| stage | runs on | what happens |
|---|---|---|
| decode | Core Image | RAW to linear scene light, with Apple's tone curve, local tone mapping and sharpening turned off |
| expose | GPU | scene RGB to the exposure of each colour record, through a matrix fitted to the stock's spectral sensitivities; then the light scatters in the emulsion, which softens the picture |
| halation | Neural Engine | light that passes through the emulsion, reflects off the back of the base and exposes it again, as a near and a far glow, mostly into the red record |
| inhibition | Neural Engine | developer exhaustion and DIR-coupler inhibitors diffuse sideways from dense areas and slow development nearby. This gives edge effects and stronger colour separation |
| develop | GPU | the crystals behind every pixel: sizes from the emulsion's distribution, a Poisson count of absorbed photons each, a latent image for those that caught at least four, a chance of starting to develop that grows with the latent image and the development time, and dye from each started crystal that grows with the time and falls with the inhibitors around it |
| print | GPU | the optics that scan or print the negative blur it, grain and all; the lab meters the negative and corrects the print exposure; the negative is printed spectrally onto colour paper (see [The print](#the-print)) |
| scan | GPU | with `--print scanner`, and for black and white: a scanner sets its black point on the film's fog, balances the channels and prints through a paper curve set up for a normal negative. Like a lab scanner's auto-levels it takes back about half of a film's departure from normal contrast, so soft films still print a little soft and contrasty or pushed ones a little hard |

Each colour record has three emulsions: fast with large crystals, medium, and
slow with small crystals. Their sum gives the long straight characteristic
curve of a negative. Nothing in the code draws that curve; `soup curve`
measures it by developing crystals. With `--plot` it draws the curves in the
terminal, each layer in its own colour, in braille characters with two dots
across and four down each; `NO_COLOR` or a pipe leaves the colours out.

**Crystals are counted by size class, not visited one by one.** Each
emulsion's crystals are split into 32 equally likely sizes. For each pixel and
size, soup works out the chance that a crystal of that size starts to develop
(averaged over how many photons it might have caught) and draws how many do
from a Poisson distribution. Because crystals are scattered at random and develop
independently, that gives exactly the same statistics as visiting every
crystal, and the cost doesn't grow with the count. That matters: matching
Portra 400's published granularity takes about 470 billion crystals per 35mm
frame, which would take over 10 s one at a time and takes 1.8 s this way.

Those counts are higher than real film coats. Real film suppresses grain in
ways soup doesn't model, such as inhibitors from one developing crystal
slowing its neighbours, so the count stands in for them. Crystal sizes come
out realistic: Pan F's largest are 0.43 µm and Delta 3200's 2.2 µm.

Bigger frames (`--frame 56` for 6x6) put more crystals behind each pixel, so
grain gets finer, as it does on medium format.

**Development is progressive.** A crystal that has started to develop goes on
reducing its silver for as long as the film is in the developer, so the dye
it leaves grows with development time, up to all the crystal can give.
Standard development stops short of that. Pushing therefore raises contrast
as well as speed: `--push 1` gives a black-and-white film 45% longer and about
40% more contrast, and a colour negative 15% longer, as Kodak's C-41
instructions do, and about 14% more. Inhibitors slow the same growth. A
stock's curves are measured on large neutral patches, so inhibition is
counted from the level such a patch has: where there is less inhibitor than
that, as on the dense side of an edge, crystals form more dye, and where
there is more, as in a thin layer beside a dense one, they form less.

**Sharpness has two parts.** Light scatters in the emulsion before any
crystal absorbs it, so that blur is applied to the exposure, ahead of
development: it softens the picture and leaves the grain alone. How far the
light scatters comes from each sheet's MTF curve. On the black-and-white
sheets modulation falls with frequency as a Gaussian blur's does; on the
colour sheets it falls far more slowly at high frequencies, as a spread with
long tails does, so colour stocks get one. The layers of a colour film are
not equally sharp: Portra 400's softest is its red layer, at the bottom of
the film, and Vision3 500T's is its blue. A colour stock whose sheet has
been traced has a scatter for each layer. The optics that scan or print the
negative blur it again after development, grain included, by the same
2.5 µm (sigma) for every stock. So grain is crisper than the picture it is
made of, as it is on film.

**The grain microscope** (`soup microscope`) develops a small patch again on
the CPU, from the same random streams as the GPU, and places each developed
crystal at its own position, so it shows the crystals that made the grain in
the print. It shows the negative as it would look on a
light table: dye clouds over the orange mask for colour, and silver grains for
black and white.

**Why only some stages run on the Neural Engine.** The Neural Engine runs
neural-network layers in half precision and has no random numbers, so it
can't develop crystals. Halation and inhibition are large blurs and channel
mixes, which is exactly what it is built for. soup writes them as Core ML
networks of depthwise Gaussian convolutions and 1x1 mixes.

Measured on an M4 at 24 megapixels:

- One halation pass takes 1.35 ms on the Neural Engine, 3.4 ms on the GPU and
  8.0 ms on the CPU.
- Loading the networks onto the Neural Engine takes about 35 ms per process,
  and the CPU needs about 3 ms. For a single photo the CPU therefore finishes
  these stages slightly sooner. Across a roll the Neural Engine wins.
- `--optics gpu` or `--optics cpu` runs them elsewhere for comparison.

Development takes about 1.8 s per 24-megapixel colour frame and 0.6 s for
black and white, whatever the stock's grain.

## Tests

```bash
cargo test --release
```

Among them:

- The GPU develops the same crystals as the CPU model, pixel by pixel.
- Every stock measures as its datasheet says (speed, contrast, granularity).
- Every stock with reference curves can be scored against them, and film
  that spreads nothing has a flat modulation transfer function.
- Light scatters across an edge on the GPU as the stock's scatter says.
- Developed pixels average to the exact expected density, and the Poisson
  draws have the right mean and variance.
- The Neural Engine's half-precision halation matches the CPU's to within
  0.5%.
- Every stock's density rises with exposure.
- Pushing raises density, and a started crystal forms more dye given
  longer.
- The chance of a crystal starting to develop matches a sum over every
  photon count.
- soup's CAM16 agrees with the published worked example, and comes back to
  the colour it started from.
- Prints keep their metadata in JPEG, PNG and TIFF.

The tests need a Mac with Metal and Core ML.

A debug build of `soup edit` can save its window as a PNG, for looking at
the design where the screen can't be recorded: with `SOUP_EDIT_SNAPSHOT`
set to a path, it saves the window there a second after the first preview
and quits.

```bash
cargo build
SOUP_EDIT_SNAPSHOT=window.png ./target/debug/soup edit photo.dng
SOUP_EDIT_SNAPSHOT=crop.png SOUP_EDIT_SNAPSHOT_CROP=1 ./target/debug/soup edit photo.dng --crop 4:5
```

## Video

soup develops video clips (`.mov`, `.mp4`, `.m4v` and `.mxf`, anything
macOS can play) frame by frame, and saves the result as a ProRes 422 HQ
movie beside the clip:

```bash
soup develop clip.mov                          # writes clip-portra400.mov
soup develop clip.mov --stock vision3-500t --frame 12.52 --meter-at 4.5
soup develop clip.mov --from 1:20 --to 1:25    # renders five seconds of it
```

Every frame is developed on its own crystals, so the grain moves as it does
on a projected film. The lab meters one frame, by default the one in the
middle of the clip, and prints every frame at that exposure, so the
brightness doesn't pump from shot to shot as it would if each frame were
metered. `--meter-at SECONDS` picks the frame, and `--no-auto-print` turns
metering off, printing every frame at `--print-exposure`.

`--from` and `--to` render part of a clip, to try a look without waiting
for the whole of it. Each takes seconds (`80`) or minutes and seconds
(`1:20`, `1:20.5`); the frame shown at `--to` is the first one left out.
Without `--meter-at`, the lab then meters the middle of the part rendered.
Every frame keeps its own grain, weave and flicker, so a part comes out
exactly as it does in a render of the whole clip, and its sound is cut to
match.

The film is Super 35 unless `--frame` says otherwise: 24.89 mm on its long
side, the frame of most cinema cameras. `--frame 12.52` is Super 16 and
`--frame 5.79` Super 8, each with coarser grain.

A small frame can't hold a 4K picture's detail. Scattering in the emulsion
and a scanner's optics spread the picture by 4 to 5 µm on the Vision3
stocks, and pixels finer than that hold next to nothing more. So soup
develops each frame no finer than that, about 1,200 to 1,400 pixels across
for Super 8 and 2,500 to 3,000 for Super 16, and then scales the print back
up to the clip's size, with the same grain and detail. On a 4K clip, Super 8
renders about three times as fast and Super 16 one and a half times; Super
35 at 4K is already coarser than the spread and develops at full size.

Film never holds quite still. Each frame weaves a little as the film moves
in the gates of the camera, the printer and the projector: partly a slow
drift as it wanders against the gate's edge guide, partly a jump from one
frame to the next as the claw pulls it down. And no two frames get quite
the same exposure, so the picture flickers. soup does both, from the seed,
so a render can be repeated exactly:

- `--weave` sets the weave as a multiple of a well-kept camera and
  projector's, about 12 µm across the film and 8 µm along it, root mean
  square. The weave is the same on the film whatever its size, so Super 8
  weaves four times as much for its size as Super 35, as it does. `0`
  holds the frames still.
- `--flicker` sets the flicker as a multiple of about 0.03 stops of
  exposure. `0` turns it off.

Both default to 1 for clips. The frame moves as a whole, grain and all, as
a projected print does, and the picture along the edge is repeated into the
gap the move opens.

### Footage

soup has to know how the camera turned light into pixels. Rec.709 and HLG
clips say so, and so do Apple Log and Apple Log 2 from an iPhone. Other
cameras' log footage looks like Rec.709 to macOS, so name its format with
`--log`:

| `--log` | Curve | Primaries |
|---|---|---|
| `auto` (default) | read from the file | read from the file |
| `none` | Rec.709 or HLG, as tagged | as tagged |
| `apple-log` | Apple Log | Rec.2020 |
| `apple-log2` | Apple Log | Apple Wide Gamut |
| `slog3` | Sony S-Log3 | S-Gamut3.Cine |
| `slog3-sgamut3` | Sony S-Log3 | S-Gamut3 |
| `vlog` | Panasonic V-Log | V-Gamut |
| `logc3` | ARRI LogC3, EI 800 | ARRI Wide Gamut 3 |
| `logc4` | ARRI LogC4 | ARRI Wide Gamut 4 |
| `clog3` | Canon Log 3 | Cinema Gamut |
| `flog` | Fujifilm F-Log | F-Gamut (Rec.2020) |
| `flog2` | Fujifilm F-Log2 | F-Gamut (Rec.2020) |
| `nlog` | Nikon N-Log | Rec.2020 |

Each curve and gamut is the one the camera's maker publishes. Log footage
keeps its highlights, so halation comes from the light the camera
recorded; in Rec.709 and HLG footage, soup looks for clipped highlights as
it does in photos.

### Output

The film is printed and saved as Rec.709 video, encoded for a BT.1886
display (gamma 2.4), the standard for HD. Clips are printed on print
film by default, so they look as a cinema print looks projected, with
clear film as the video's white. `--print paper` prints onto paper as for
photos; `--print scanner` scans the negative, as a telecine would. The movie keeps the clip's frame rate, its timecode start and its
sound, which is copied across untouched. A phone clip shot upright comes
out upright.

The movie is written under a hidden name and renamed when it is finished,
so a render cut short leaves nothing behind.

### Editing a clip

`soup edit clip.mov` opens the clip with a timeline under the picture. Drag
it to a frame and set the look on that frame; the frame number and the time
show beside it. **Render** develops every frame as `soup develop` does,
metering the frame on screen if **The lab meters the frame on screen** is
ticked. To render part of the clip, drag to its first frame and click
**Start here**, then to its last and click **End here**; **Whole clip**
goes back to every frame. Under the time, the timeline says what a render
will hold. The status line shows the progress and the time left, and **Stop**
ends the render and deletes the unfinished movie. The window keeps
responding while it renders. **Warmth** and **Tint**, under **Print**,
time the colour as `--warmth` and `--tint` do, for photos and clips alike.
**Gate weave** and **Flicker**, under
**Motion**, set `--weave` and `--flicker`; the preview shows each frame
moved as it will be in the render.

## Limits

- **A RAW file has three colour channels, not a spectrum.** Film records and
  camera sensors see colour differently. soup fits a 3x3 matrix per stock that
  best predicts the film's exposure from the camera's, over a few thousand
  simulated surface colours, but colours that a sensor sees as equal and film
  would not, or the reverse, can't be told apart.
- **Some datasheet values are estimates**, marked in `src/datasheets.rs`:
  granularity for Kodak still films and all Ilford films, the strength of
  Fujifilm's fourth layer, saturation, Phoenix's contrast (its sheet plots
  relative exposure), and Ilford and Foma spectral curves, converted from
  tungsten-lit wedge spectrograms. Discontinued and repackaged films are
  modelled on their last sheet; CineStill 400D's origin is unconfirmed.
- **Push behaviour is fitted to two films.** How fast contrast builds with
  development time was chosen to fit the Tri-X and T-Max 100 sheets in
  D-76, and every stock uses that rate. No colour sheet plots contrast
  against time, so a pushed colour negative is the least certain: its
  developer time follows Kodak's C-41 instructions and its gain in contrast
  is the black-and-white films'.
- **Curve shapes are fitted to four sheets.** A stock without traced curves
  takes its curve's shape from the emulsions it shares with one that has
  them, or from a set chosen by hand, and only three numbers per layer come
  from its own sheet. `soup validate` lists where the traced stocks still
  differ from theirs.
- **The other Vision3 stocks keep Kodak's exposure index as their speed.**
  Vision3 500T's sheet shows it reaching its speed point two thirds of a
  stop earlier than an ISO 500 film would, and soup now calibrates it to
  ISO 800. The 50D, 200T and 250D sheets haven't been traced, so those
  stocks may be as much too slow.
- **Colour reversal (slide) films aren't supported**: Velvia, Provia and
  Ektachrome need a reversal process and a positive scan.
- **Clipped highlights are a guess.** Halation depends on how bright a lamp
  really was, and a sensor stops at its clip level. soup detects the clip and
  takes clipped lights to be four times brighter (`--clip-boost`). Apple's RAW
  decoder pulls clipped highlights to neutral, so the colour of a clipped lamp
  is lost too.
- **Apple ProRAW is already processed.** It is a merge of several frames with
  demosaicing done. soup still reads it as linear light.
- **The chemistry is a rate model.** Development time and inhibition are
  modelled; developer type, temperature, agitation and reciprocity failure are
  not.
- **The print's curves were read off plots by eye**, so expect errors of a
  few hundredths in density and a few nanometres in wavelength. Every colour
  negative uses Vision3's dyes and an ideal mask, so stocks differ in the
  print through their sensitivities, contrast, D-min and inter-image
  effects, not their dyes.
- **The viewer's paper is a perfect white.** soup's paper has no base
  density or optical brighteners, so its white is as bright as a white
  card; real paper reflects about 90% and is slightly blue.
- **The appearance match is a model.** CAM16 predicts average observers in
  simple scenes, and soup assumes a mid-grey room around both the print and
  the screen.
- **The print film is one stock, read off its sheet.** Its curves were
  read by eye from a small plot, every layer shares one curve shape, and
  the projector's lamp is a black body rather than a measured xenon
  spectrum. The print is shown with the clear film as white, as the eye
  adapts to it; a dark cinema also changes how contrast looks, which soup
  doesn't model.
- **Weave and flicker are estimates.** Steadiness specifications give the
  most a camera or projector may move a frame, not how much they usually
  do, so the sizes are our estimate for well-kept equipment. Frames don't
  turn as they weave, and there is no dust, scratches or splices.
- **Video is darker in QuickTime than in an editor.** soup tags its movies
  Rec.709, and QuickTime Player shows Rec.709 slightly lighter than a
  BT.1886 display would, as it does for every Rec.709 movie. Final Cut Pro,
  DaVinci Resolve and a TV show it as intended.
- **Apple Log 2 is only detected on macOS 26.** Older macOS doesn't know its
  tag, so name it with `--log apple-log2`.
- **Full-range log footage is a guess.** Log curves are defined on code
  values, and soup reads them as the file stores them, which is what the
  makers' video-range files do. Full-range files are rarer and may not be
  meant the same way.
- **Most colour stocks have one sharpness for all three layers.** It comes
  from one point of the sheet's green curve, the frequency at which it
  crosses 50%. Only `portra400`, `vision3-500t` and `cinestill800t` have a
  scatter for each layer, fitted to whole curves, and on those two sheets
  the softest layer halves modulation at about two thirds of the green
  layer's frequency.
- **The full frame leaves out the dye clouds**, which are much smaller than
  the scanner's blur. The microscope draws each crystal's own.

## Using it from ream

ream has a soup plugin (`src/ream/plugins/soup.py` in ream). `⌥⌘F` opens it,
and right-clicking an image shows a **film** fold. It develops the selected
images in place, or RAW files from disk onto the canvas. It runs this program
in the background and finds it on the PATH, in `~/.cargo/bin` or at
`REAM_SOUP`, so reinstall soup with `cargo install --path .` after changing
it.

`soup develop` is built to be called this way. It takes paths in and writes
paths out, prints each output path on stdout and sends its report to stderr.
It exits non-zero if any frame failed. Developing several files in one call
keeps the Neural Engine models loaded.
