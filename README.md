<div align="center">

# AgIsoTerminalDesigner 🚜

— <ins>**Ag**</ins>riculture <ins>**ISO**</ins>-11783 Virtual <ins>**Terminal Designer**</ins>

The experimental graphical editor for designing a Virtual Terminal (VT) for everyone - from hobbyists to industry!

[Web Application](https://open-agriculture.github.io/AgIsoTerminalDesigner/) |
[Issues & Suggestions](https://github.com/Open-Agriculture/AgIsoTerminalDesigner/issues) | [Discord](https://discord.gg/uU2XMVUD4b) | [Telegram](https://t.me/+kzd4-9Je5bo1ZDg6)

[![Last Commit](https://img.shields.io/github/last-commit/Open-Agriculture/AgIsoTerminalDesigner)](#)
[![License](https://img.shields.io/github/license/Open-Agriculture/AgIsoTerminalDesigner)](LICENSE)
[![](https://img.shields.io/static/v1?label=Sponsor&message=%E2%9D%A4&logo=GitHub&color=%23fe8e86)](https://github.com/sponsors/GwnDaan)

![HEADER](docs/images/readme-header.png)

</div>

> AgIsoTerminalDesigner simplifies creating and editing object pools for ISOBUS terminals by providing a graphical interface, enabling anyone to design their own virtual terminal interfaces.

- [Current Status](#current-status)
    - [Features](#features)
    - [What's Next](#whats-next)
    - [Supported Objects](#supported-objects)
- [Installation](#installation)
    - [Prerequisites](#prerequisites)
    - [Running standalone](#running-standalone)
    - [Running the Web Application](#running-the-web-application)
- [Contributing](#contributing)
- [Disclaimers](#disclaimers)

## Current Status

This project is under **active development**. While some features may not yet be fully supported or fully compliant with AEF standards, improvements are ongoing.

### Features

- [Web version](https://open-agriculture.github.io/AgIsoTerminalDesigner/) for easy access
- Load and save object pools from/to files
- Browse the focused mask's placement and linked soft-key hierarchy, or search all objects by name/ID
- Rearrange the workspace with dockable tabs, splits, and floating panes; layouts persist locally
- Follow the system appearance or choose coordinated light and dark themes
- Rename objects by double-clicking their hierarchy row or pressing F2; name and property edits commit on Enter or focus loss
- Filter the Add Object menu by typing, and import multiple images into Graphics in one file selection
- Use hyperlinks to navigate to referenced objects
- Preview multiple data/alarm masks with their linked soft keys on one canvas; edit the focused mask with undo/redo
- Limit selecting macro's and object references to allowed types only.
- Assign allowed references to object pointers and switch their active target with a dropdown in the properties panel. Empty lists keep unrestricted selection; lists are saved in `.aitp` projects, while IOP export contains only the active target.
- Edit object attributes in Properties, including editors for palette colours, colour maps, languages, Macro commands, NAME fields, object labels, input code planes, and Graphic Data images
- Common new objects start with a usable size, and required Font or Line Attributes are filled in; missing required references are marked
- Reuse groups of objects as components, manage shared Font, Line and Fill Attributes, replace every reference to an object, and reassign object IDs
- Convert images to Picture Graphics: pick the format, colour mapping and transparency, store a smaller image, and compare the sizes
- Check, preview and export one design for several physical terminals, with scaling and VT2/VT3 replacements; see the [design guidelines](docs/iop-design-guidelines.md)
- Import a pool split over several IOP files; export an IOP, a C header with object IDs, or a CLI ZIP

### Interactive layout editor

Check masks in the Objects pane to preview them side by side. Click a mask row or its preview to focus it; clicking the focused row again clears its hierarchy. The mask-list filter and pool-wide object filter work independently. Zoom/pan is shared, while soft-key pages are independent per mask. Select placements in the canvas or objects from the hierarchy. Dragging updates the selected placement within its current parent. Parent bounds, dimensions, local coordinates, alignment guides, and spacing measurements appear during editing. Dragging and resizing stop at parent boundaries. Sidebar and CLI edits that introduce or increase overflow are rejected, including parent and mask-size reductions. Shared dimensions must fit every placement. Existing out-of-bounds layouts can still be loaded and repaired without increasing their overflow.

| Control | Action |
| --- | --- |
| Shift-click / drag empty canvas | Toggle selection / marquee selection |
| Double-click or Enter / Shift+Enter | Enter children / select parent |
| Ctrl-click / Ctrl-marquee | Select nested objects |
| Shift-drag / Ctrl-drag | Constrain movement / bypass snapping |
| Alt-drag / Ctrl+D | Duplicate independently editable primitive objects and positioned descendants |
| F2 | Rename the selected hierarchy object |
| Alt-hover | Measure spacing to another object or the parent |
| Arrow / Shift+Arrow | Move by 1 / 10 pool pixels |
| Resize handle + Shift / Alt | Preserve aspect ratio / resize from center |
| Delete / Escape | Remove selected placements / cancel a gesture or clear selection |
| Ctrl+N / Ctrl+G | Add an object / group the selection into a Container |
| Space-drag, middle mouse, or right mouse drag | Pan (stationary right-click opens the context menu) |
| Ctrl-wheel | Zoom around the pointer |
| Shift+1 / Shift+2 | Fit mask / fit selection |

The canvas toolbar provides X/Y and supported W/H fields, alignment/distribution, snapping switches, an optional grid overlay, and a shortcut reference. Grid spacing follows zoom automatically, down to one pool pixel, independently of snapping. Alignment and distribution operate on selections sharing a parent; hold Shift while aligning to align the selection as a group to that parent.

Right-click the canvas to add an object right there, group the selection, or align it. **Add object here** only lists objects that fit under the pointer. Positioned objects go at the pointer; a new Key is added to the end of the soft key mask.

To move polygon points or line ends on the canvas, tick **Edit points** in Properties.

Moving a repeated reference updates its exact child-list occurrence. Resizing changes the shared object's dimensions at every reference; the toolbar identifies shared dimensions. Removing a placement retains its primitive object definition in the pool. Component instances move and duplicate as units; their internal geometry stays controlled by their component definitions.

Switch the canvas to **Preview** to run local animations and visual macros against a temporary copy of the pool. Use **Reset** to restart from the current design, select a mask, press its keys and buttons, or run a macro directly. Playback values and Graphics Context drawings do not enter project history or saved files. Runtime errors appear above the preview. Selecting a VT2 Auxiliary Type 1 object also shows its designator in Properties. Meters, bar graphs and buttons (pressed, latched and disabled) are drawn like AgIsoVirtualTerminal draws them.

Primitive copies receive fresh object IDs and metadata identities. PictureGraphic placements reuse the original image object, including pictures inside copied parents. Internal references within the copied positioned subtree are remapped; external styles and resources remain shared. Component copies retain their master and overrides. Completed gestures and numeric edits each create one undo action.

Properties provides Duplicate for the selected placement, or an unplaced copy for a standalone copyable object. Delete removes the selected placement and keeps its object definition. Drag hierarchy placements near a row's top or bottom to reorder siblings, or onto the center of a positioned parent to append inside it. Ordinary objects and component instances share the saved placement order; components move as complete instances. A floating label follows the cursor, the source stays dimmed, and an insertion line or parent outline previews valid destinations. Escape or releasing over an invalid destination cancels the move. Parent moves preserve canvas position where possible and adjust it to fit the new parent; sibling reordering keeps coordinates unchanged. ObjectPointer rows show their referenced object directly beneath them. Clicking a mask's title or uncovered background selects its properties. PictureGraphic properties show source resolution and allow either display dimension to be edited while preserving the aspect ratio.

### Output String preview

Output Strings use the selected VT version's presentation rules from ISO 11783-6:2018 §4.6.19: character-cell justification before VT4 and pixel-based justification from VT4, wrapping, control characters, and clipping to the object's dimensions. Font Attributes control character dimensions, styles, inversion, and flashing. The preview flashes on a one-second cycle; proportional fonts are available from VT4.

Imported strings retain their original bytes and decode using their ISO-8859 font character set or UTF-16LE BOM. Editing text converts it to Unicode, exported as a UTF-16LE WideString (VT version 4 and later). Unsupported proprietary encodings display a diagnostic. Export rejects strings exceeding their encoded byte-length limit. A shared String Variable is decoded separately for each rendered field; its text editor uses the first referencing field's character set.

Project Settings supports VT2–VT6 with compatibility checks, undo/redo, and version-aware authoring and preview. VT2/VT3 export uses the consumers' 8-bit font encodings and rejects unrepresentable text. Raw IOP import asks for its target version and rejects malformed records. Existing incompatible projects remain editable for repair; binary export waits until they are compatible. New `.aitp` saves use lossless authoring format v2, while v1 files remain readable.

### Designing for real terminals

Terminals differ in VT version, mask size, designator size, fonts and touch support. Your project stays the reference design; the designer evaluates and converts copies of it.

- **Project → Project Settings… → Terminals** lists measured terminals and your own. Profiles and selected targets are saved in the `.aitp` project, never in an IOP.
- **Canvas → Terminals** shows masks, soft keys and designators on each target side by side: *Unscaled* as an unchanged upload would look, and *Adapted* after conversion.
- **Project → Terminal Compatibility** lists findings per terminal with measurements and what to change.
- **File → Export for Terminals…** writes a ZIP with an IOP and a `report.json` per terminal. Object IDs stay the same in every variant. Terminals with unresolved errors get only a report.

Normal saving and IOP export keep their own rules and are never blocked by findings for other terminals. Read the [design guidelines](docs/iop-design-guidelines.md) before you start a pool.

### What's Next

The list below outlines some of the features and improvements that are planned to be implemented in the future. The order is a good indication of the priority.

- Preview Window Mask and Key Group objects.
- Show a pop-up when creating a new object for initial configuration.

If you have any suggestions or would like to contribute, feel free to open an issue or submit a pull request!

### Supported Objects

All object types from VT2 to VT6 can be created and edited. The canvas previews most visible objects. Window Mask and Key Group have no preview yet, and auxiliary designators that depend on runtime assignments show a placeholder. Open an issue if something is missing or looks wrong, or even better, submit a pull request!


## Installation

### Prerequisites

- Rust toolchain (stable)
- (optional) `libgtk-3-dev` for building the native version on Linux
- (optional) [Trunk](https://trunkrs.dev/) for building the web version

### Running standalone

```bash
cargo run --release
```

### Using the standalone CLI

**File → Export CLI ZIP…** exports the open project as readable CLI commands,
PNG assets, and `build.sh`. Extract it and run `bash build.sh` with `aitd` on
`PATH`, or set `AITD=/path/to/aitd`. The script validates and produces
`build/project.aitp` and `build/project.iop`, refusing existing build outputs.
The editor preflights the complete workflow and rejects content it cannot
reproduce exactly; original available graphic files are converted to PNG.

Build the CLI without opening the desktop editor:

```bash
cargo build --release --bin aitd
```

The CLI is at `target/release/aitd`. Add that directory to `PATH`, or invoke it by its full path. Commands in the same shell share a temporary working project, while separate shells and terminals have independent sessions. Load or create a project, make edits, validate, then explicitly save it:

```bash
aitd project load machine.aitp
aitd run --file resources/changes.aitcmd
aitd validate
aitd project save machine.aitp
```

See the [CLI guide](docs/cli.md) for project lifecycle, backups, command files, validation, exports, and exit codes. CLI entity targets use case-insensitive names, with spaces, hyphens, and underscores treated equivalently; fixed protocol IDs can be set with `--override-id`. The [standalone example](examples/standalone/README.md) runs the complete workflow without a desktop editor or display. Browser-based editing remains available through the [Web Application](https://open-agriculture.github.io/AgIsoTerminalDesigner/).

### Running the Web Application

```bash
trunk serve --release
```

Then open your browser at `http://localhost:8080`.

## Contributing

This project is still a work in progress, and contributions are appreciated! Feel free to open issues or submit pull requests to help improve the project.

## Disclaimers

Because this software is licensed under the GPL v3.0, you may not include this software in any closed source software, nor link to it in any way from closed source software.

This project is not associated with the Agricultural Industry Electronics Foundation (AEF) in any way.

This project is not associated with the International Organization for Standardization (ISO) in any way.

Don't ask us to share the ISO standards with you. We can't. You have to buy them from ISO. We don't have the right to share them with you.

This software was not created to compete with any commercial or open-source software. It was created to help hobbyists and professionals alike learn about and experiment with ISOBUS.
