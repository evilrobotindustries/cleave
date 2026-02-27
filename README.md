# cleave

A CLI tool that compresses and splits files into small chunks, and reassembles them.

*Cleave: to split apart, and to bring together.*

## Usage

```sh
# Compress & split
cleave -s 10KB myfile.bin
cleave --size 1MB report.txt data.csv
cleave -s 3KB *.patch

# Reassemble & extract (pass base names or part files)
cleave join myfile.bin
cleave join *.zip.*
```

Splitting produces numbered parts with zero-padded suffixes:

```
myfile.bin.zip.001
myfile.bin.zip.002
myfile.bin.zip.003
```

Joining accepts base names (`myfile.bin`) or part files (`myfile.bin.zip.001`) — duplicates are resolved automatically. Missing parts are detected before reassembly.

## Options

- `--size, -s <size>` — chunk size per part (required for splitting). If the compressed file fits within this size, it is kept as a single `.zip`. Accepts bytes (`3072`) or suffixed values (`3KB`, `1MB`).

## Requirements

- `zip` and `unzip` on your `PATH` (standard on most Linux/macOS systems)

## Install

```sh
cargo install --path .
```
