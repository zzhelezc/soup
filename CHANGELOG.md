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
[0.2.0]: #020---2026-12-17
[0.1.0]: #010---2026-12-17
