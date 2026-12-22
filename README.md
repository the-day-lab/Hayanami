# Hayanami (Waveform Viewer)

English | [日本語](README.ja.md)

**[Download the latest release](https://github.com/the-day-lab/Hayanami/releases/latest)**: unzip and run `Hayanami.exe` (Windows x64).

A Windows app that loads CSV / TSV time series quickly and compares them in many graphs (up to 50 by default).

![Hayanami screenshot](images/screenshot.png)

## Features
- Drag and drop CSV / TSV files, folders, ZIP files, gzip files such as `data.csv.gz` or Excel `.xlsx` (up to 32 sources)
- Zoom and pan, synced graphs, overlay, difference, thresholds, moving average
- Statistics, linear fit and A/B comparison of a selected range
- Scatter plot, histogram, FFT and spectrogram
- Image output to BMP / PNG / PDF / clipboard, export to CSV / TSV
- Reload with F5 (or follow appended data); load a table copied from Excel with Ctrl+V
- Time offset per data set; calculated columns (factor and offset, products, powers, rate of change, integral, low-pass)
- Go to a date/time (Ctrl+G), marks with notes (M), save and load layouts
- Logarithmic Y axis, FFT in dB

## Language
The UI is Japanese when the Windows display language is Japanese, and English otherwise. You can also switch it in "View" → "Language", or pass `--lang=ja` / `--lang=en` at startup (that run only).

## Saved settings
On exit the app saves the theme, language, display settings, grid line counts, whether the column list and side panel are open, window position and size, and recent files to `Hayanami.ini` next to the exe, and restores them at the next start. Loaded files, column choices, limits and Y ranges are not saved. Delete the file to restore the defaults. In a folder that is not writable, the app runs without saving.

## Adjusting data and tools
| Goal | How |
|---|---|
| Re-read files that grew | F5, or "File" → "Follow appended data" |
| View a copied table | Copy it with its header row, then Ctrl+V |
| Compare data with different start times | "Actions" → "Time Offset" → "Align starts" (turn on "Sync date/time") |
| Line up two recordings of the same event | "Actions" → "Time Offset" → "Line up by waveform" finds the offset by cross-correlation |
| Convert between time zones | "Actions" → "Time Offset" → "Set from time zones" |
| Use another column as the X axis (XY view) | Right-click a graph → "X axis", or "X axis (all graphs)"; "Connect points" draws lines |
| Open a scatter plot or histogram | Right-click a graph → "Scatter Plot (Graph N)" etc. Zoom the scatter plot with the wheel (X, Y or both); "View" shows 3+ columns (color, several Y, all pairs, 3D); set histogram bins by count, width, min and max |
| Reach common actions | Right-click a graph (dragging shows statistics) |
| Convert units or combine columns | "Actions" → "Add Calculated Column", e.g. `[V]*0.001+5`, `[V]*[I]`, `diff([pos])`, `integ([flow])`, `lpf([V], 10)`, `hpf([V], 0.5)`, `movrms([V], 1)`, `sqrt([ax]^2+[ay]^2)`, `if([temp] > 80, 1, 0)` |
| Count threshold violations | Select a graph with thresholds; the count and total time appear at its bottom right |
| Go back to the previous zoom | Alt+Left / Alt+Right, or the mouse back/forward buttons |
| Keep several sets of graphs | "View" → "Add View" makes tabs, each with its own graphs |
| Undo a change to the graphs | Ctrl+Z (redo with Ctrl+Y): placing columns, reordering, overlays, fields and marks |
| Look at a given date/time | "View" → "Go to Time Range" (Ctrl+G) |
| Mark a point of interest | Point at a graph and press M; notes in "Actions" → "Marks" |
| See the trend with a fitted line | Right-click a graph → "Add Trend Line": linear, polynomial, exponential, log or power, with the formula and R^2. Also `fit([V], 2)` as a calculated column |
| Find every place a value goes above or below a level | "Actions" → "Find Events" (also on the graph right-click menu): bands on the graphs, jump to each, mark one or all |
| Rebuild the same screen | "File" → "Save layout" / "Load layout" (`.hylayout`). A `.hylayout` file can also be dropped together with the data |
| Open a file again | "File" → "Recent files" |
| Choose the header row, or read only part of a file | "Data Management" → select one item → "Read...": header row (auto, none or a line number), the range of rows (from line ... to line ...) and of columns. The date column stays the X axis even outside the column range; the X axis can also be switched to the row number. Dropped files are still read automatically |
| See values of very different size | "View" → "Logarithmic Y axis", "dB" in the FFT window |

## Screen layout
```
+----------+-------------+---------------------------+
| Columns  | Side panel  | G1 Src1 temp              |
| [Src v]  | Graph 1     |  ~~~~~~~~~~~~~~~~~~~~~~~  |
| [filter] | Limit  ALL  +---------------------------+
| Ov G# .. | Y range ALL | G2 Src1 press  G3 Src2 .. |
| Ov1 2 .. | ...         |  ~~~~~~~~~~~~~~~~~~~~~~~  |
+----------+-------------+---------------------------+
```

| Area | Role |
|---|---|
| Columns | The column list. Lists the loaded columns; "Source" and "Filter" narrow it |
| Side panel | Its fields apply to the selected graph only (click a graph to select it; orange frame). "ALL" copies a value to every graph |
| G1 ... | The graphs. One per column placed, and columns can be overlaid. The number of graphs and of columns per graph are limited in Display Settings (default 50) |

![Dragging columns from the list to place and overlay graphs](images/demo.gif)

- Click a graph to select it; Ctrl+click selects several. Esc or a click on an empty part of the column list clears the selection. With several selected, a changed field is set in all of them.
- Double-click a row of the column list to overlay it onto the selected graph (with none selected: a new graph).
- Drag a row onto a graph: the center overlays it, the top or bottom edge inserts a new graph, the left or right edge of a column makes a new column (Esc cancels).
- Right-click a row to put it on a new or the selected graph, select the graphs showing it, give it a unit (shown in the legend, axis, tooltip and statistics, and saved with the layout), or remove it. Legend entries can also be removed by right-click.
- Enter N in "Thin" to use one point out of every N for the display, statistics and CSV/TSV (visible graphs).
- An overlaid graph has a number such as `Ov1` at its top left (as in the list's "Ov" column).
- The arrow at the top right folds the column list or the side panel into a narrow strip (Ctrl+B also folds the side panel).

## Arranging graphs
With two or more graphs, each has a handle (dots) at its top left. Drag it and drop (Esc cancels):

| Drop position | Result |
|---|---|
| Above or below another graph | Reorder |
| Center of a row (blue frame) | Overlay onto that graph (not for the top graph) |
| Right edge of a column (blue band) | Move to a new column on the right (up to 10 columns) |

To separate an overlaid graph, drag its legend entry (`G2 …`) and drop it between rows or at the right edge of a column. Dropping it on the center of another graph moves the overlay there.

- "View" → "Back to 1 column" puts all graphs back into one column.

## Supported data
| Item | Details |
|---|---|
| Format | `.csv` (comma separated, or semicolon separated with decimal commas such as `21,5`), `.tsv` (tab separated), also inside `.zip` / `.gz`; Excel `.xlsx` / `.xlsm` (each sheet is one data set) |
| Encoding | UTF-8, Shift_JIS (CP932) |
| X axis | The first date column from the left, else a UNIX time column (header contains `unix` / `epoch`, shown in local time), else the row number |
| Date format | `2026/01/31`, `2026-01-31 12:34`, `2026/01/31 12:34:56.789`, `2026-01-31T12:34:56`, and year last such as `31/01/2026` or `01.31.2026` (day or month first is chosen in Display Settings when unclear) |
| Header row | Used for column names if present; lines before the table are skipped. Can be set by line number in "Data Management" → "Read..." |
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
- When the header is found wrongly, set it by line number in "Data Management" → "Read..."; lines such as units between the header and the data are skipped.
- Extra lines in the data are skipped when there is a date column. Without one they count as rows, so row numbers shift.

Empty or non-numeric values are bridged by a line. Turn on "Break lines where values are missing" in "Display Settings" to break the line instead.

Try it with the files in `samples/`.

## Load time and size guide
Measured on the development PC. Speed depends on your hardware.

- CPU: Intel Core i7-11700K (8 cores, 16 threads)
- Memory: 32 GB
- Storage: NVMe SSD
- OS: Windows 11

| Rows (999 columns) | File size | Load (first run) | Load (later runs) | Peak memory |
|---|---|---|---|---|
| 10,000 | 56 MB | 0.3 s | 0.1 s | about 0.1 GB |
| 100,000 | 561 MB | 1.7 s | 0.7 s | about 1.0 GB |
| 1,000,000 | 5.5 GB | 16.8 s | 5.7 s | about 7.7 GB |

- Time to read the file and prepare it for display (drawing not included). "Later runs" means the file is already in the Windows cache.
- The limit is set by free memory, not by file size. Allow roughly rows × (columns + 1) × 8 bytes, plus 0.5 GB. If it is not expected to fit, loading is canceled with a message.

## Build
Requires the Rust GNU toolchain (`stable-x86_64-pc-windows-gnu`).

```powershell
rustup override set stable-x86_64-pc-windows-gnu
cargo build --release
```

The executable is `target\release\hayanami.exe`.

## Development
This app is developed with AI (Claude).

- Editor: Antigravity IDE
- AI: Claude Code for VS Code (extension), mainly with Claude Sonnet models
- Feature and improvement ideas: Claude and Gemini (merged and implemented with Claude)
- Language: Rust (GNU toolchain)

If you rely on the analysis results for important decisions, check them against the source data.

## License
MIT License
