# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- This crate is now `no_std`, you can use it even on platforms which don’t provide the `std` crate.

## [0.5.2] - 2024-07-22

### Added

- Add SCRAM client extensions support (thanks to Lucas Kent)
- Update to edition 2021
- Add tls-exporter channel binding
- Update dependencies

### Changed

- Swap sha-1 dep to sha1

### Removed

- Remove `ignore` keyword from doc-tests
- Remove unneeded allocation in `client::mechanism::scram::Scram::initial`

### Fixed

- Use the right name for SCRAM with channel binding
- Fix clippy lints and compiler warnings

## [0.5.1] - 2023-08-20

### Added

- Use module FQNs in macro (thanks Raman Hafiyatulin)

### Changed

- Move sasl-rs to the xmpp-rs repository at https://gitlab.com/xmpp-rs/xmpp-rs.
- Bump dependencies

### Fixed

- Update LICENSE file to reflect 0.5.0 changes
- Fix SASL ANONYMOUS service side (#11)

## [0.5.0] - 2021-01-12

### Changed

- Relicensed to MPL-2.0 from LGPL-3.0-or-later.
- Made all of the errors into enums, instead of strings.
- Replaced rand\_os with getrandom.
- Bumped all dependencies.

## [0.4.2] - 2018-05-19

### Changed

- Marc-Antoine Perennou updated the openssl and base64 dependencies to 0.10.4 and 0.9.0 respectively.
- lumi updated them further to 0.10.7 and 0.9.1 respectively.
