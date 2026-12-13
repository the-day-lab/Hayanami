# Hayanami (Waveform Viewer)

English | [日本語](README.ja.md)

A Windows app that loads CSV / TSV time series quickly and compares them in up to 10 graphs.

## Features
- Drag and drop CSV / TSV files, folders or ZIP files (up to 32 sources)
- Zoom and pan, synced graphs, overlay, difference, thresholds, moving average
- Statistics, linear fit and A/B comparison of a selected range
- Scatter plot, histogram and FFT
- Image output to BMP / PDF / clipboard, export to CSV / TSV

## Language
The UI is Japanese when the Windows display language is Japanese, and English otherwise. You can also switch it in "View" → "Language", or pass `--lang=ja` / `--lang=en` at startup (that run only).

## Saved settings
On exit the app saves the theme, language, display settings, graph count, grid line counts, side panel state, and window position and size to `Hayanami.ini` next to the exe, and restores them at the next start. Loaded files, column choices, limits and Y ranges are not saved. Delete the file to restore the defaults. In a folder that is not writable, the app runs without saving.

## Arranging graphs
With two or more graphs, each has a handle (dots) at its top left. Drag it and drop (Esc cancels):

| Drop position | Result |
|---|---|
| Above or below another graph | Reorder |
| Center of a row (blue frame) | Overlay onto that graph (not for the top graph) |
| Right edge of a column (blue band) | Move to a new column on the right (up to 10 columns) |

- "View" → "Back to 1 column" puts all graphs back into one column.

## Supported data
| Item | Details |
|---|---|
| Format | `.csv` (comma separated), `.tsv` (tab separated) |
| Encoding | UTF-8, Shift_JIS (CP932) |
| X axis | The first date column from the left, otherwise the row number |
| Date format | `2026/01/31`, `2026-01-31 12:34`, `2026/01/31 12:34:56.789` (year first) |
| Header row | Used for column names if present; lines before the table are skipped |
| Columns | Up to 1,024 |
| Numbered files | Files that differ only in a trailing `_number` are joined; the same name in different folders is kept separate |

### File layout

```
Optional preamble
DateTime,CH001,CH002          <- header row (directly before the data)
2026/01/31 12:00:00.000,1,2   <- data only from here
2026/01/31 12:00:00.500,3,4
```

- Put the header row directly before the data, with the same number of columns as the first data row (blank lines in between are fine). Otherwise the columns are named `Col2`, `Col3` and so on.
- A trailing comma does not add a column. If the last value of the first data row is empty, the header no longer matches.
- An extra line between the first and second data rows drops the first row.
- Two or more preamble lines like `name,number` with the same column count may be taken as the start of the table.
- Extra lines in the data are skipped when there is a date column. Without one they count as rows, so row numbers shift.

Empty or non-numeric values are bridged by a line. Turn on "Break lines where values are missing" in "Display Settings" to break the line instead.

Try it with the files in `samples/`.

## Build
Requires the Rust GNU toolchain (`stable-x86_64-pc-windows-gnu`).

```powershell
rustup override set stable-x86_64-pc-windows-gnu
cargo build --release
```

The executable is `target\release\hayanami.exe`.

## License
MIT License
