# soup

Develops photographs on simulated film, down to the silver halide crystals.

soup reads a RAW file and simulates the whole process of a film camera: light
exposing three colour records of crystals, light bouncing off the film base
(halation), development in a developer that runs out locally, dye clouds, and a
lab scanner reading the negative. Grain, latitude, highlight roll-off and the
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
  scan           0.08 s  (frame metered -4.3 stops from grey; print corrected +2.5 stops)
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
soup microscope in.dng --at 0.5,0.3           # magnify the grain
soup curve --stock gold200 --push 2           # print a characteristic curve
```

`soup develop --help` lists every option.

## The negative

`--negative` also saves the developed negative beside each print, as a 16-bit
TIFF named `<print>-negative.tif`. It shows the negative as it would look on a
light table: orange base and mask, inverted colours, with the grain, halation
and edge effects of the print. Bare base in the clearest channel is white, so
nothing clips. It works like a camera scan of real film, so you can invert it
yourself in Negative Lab Pro or similar software instead of using soup's scan.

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

A RAW file is decoded with the stock's white balance, because film has no
white-balance setting. Daylight scenes on `cinestill800t` come out blue and
tungsten-lit rooms on `portra400` come out amber, as they would on film.
`--white as-shot` keeps the camera's balance instead.

## How it works

| stage | runs on | what happens |
|---|---|---|
| decode | Core Image | RAW to linear scene light, with Apple's tone curve, local tone mapping and sharpening turned off |
| expose | GPU | scene RGB to the exposure of each colour record, through a matrix fitted to the stock's spectral sensitivities |
| halation | Neural Engine | light that passes through the emulsion, reflects off the back of the base and exposes it again, as a near and a far glow, mostly into the red record |
| inhibition | Neural Engine | developer exhaustion and DIR-coupler inhibitors diffuse sideways from dense areas and slow development nearby. This gives edge effects and stronger colour separation |
| develop | GPU | the crystals behind every pixel: sizes from the emulsion's distribution, a Poisson count of absorbed photons each, a latent image for those that caught at least four, and a chance of developing that grows with the latent image and the development time |
| scan | GPU | the dye spreads; a scanner meters the negative, sets its black point on the film's fog, balances the channels and prints through a paper curve set up for a normal negative. Like a lab scanner's auto-levels it takes back about half of a film's departure from normal contrast, so soft films still print a little soft and contrasty or pushed ones a little hard |

Each colour record has three emulsions: fast with large crystals, medium, and
slow with small crystals. Their sum gives the long straight characteristic
curve of a negative. Nothing in the code draws that curve; `soup curve`
measures it by developing crystals.

**Crystals are counted by size class, not visited one by one.** Each
emulsion's crystals are split into 32 equally likely sizes. For each pixel and
size, soup works out the chance that a crystal of that size develops (summing
over how many photons it might have caught) and draws how many develop from a
Poisson distribution. Because crystals are scattered at random and develop
independently, that gives exactly the same statistics as visiting every
crystal, and the cost doesn't grow with the count. That matters: matching
Portra 400's published granularity takes about 350 billion crystals per 35mm
frame, which would take over 10 s one at a time and takes 1.8 s this way.

Those counts are higher than real film coats. Real film suppresses grain in
ways soup doesn't model, such as inhibitors from one developing crystal
slowing its neighbours, so the count stands in for them. Crystal sizes come
out realistic: Pan F's largest are 0.35 µm and Delta 3200's 2.6 µm.

Bigger frames (`--frame 56` for 6x6) put more crystals behind each pixel, so
grain gets finer, as it does on medium format.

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
- Developed pixels average to the exact expected density, and the Poisson
  draws have the right mean and variance.
- The Neural Engine's half-precision halation matches the CPU's to within
  0.5%.
- Every stock's density rises with exposure.
- Pushing raises density.

The tests need a Mac with Metal and Core ML.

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
- **Push behaviour isn't calibrated.** Every stock pushes by the same
  development-time model, not by its sheet's time–contrast curve.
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
- **The full frame blurs dye clouds and scanner optics together**
  (`scan_spread_um`), while the microscope draws each crystal's own dye cloud.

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
