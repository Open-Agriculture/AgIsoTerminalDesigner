# Designing object pools that work on real terminals

A checklist for people and AI agents who create or change object pools. Each
rule comes from a pool that worked in one Virtual Terminal and was rejected or
badly sized on another ([#37](https://github.com/Open-Agriculture/AgIsoTerminalDesigner/issues/37)).

The designer checks most of these rules for you. See
[Checking a design](#checking-a-design).

## Checklist

- [ ] Every object, option, event and macro command exists in the oldest VT version you target.
- [ ] Every key, Working Set and auxiliary designator fits the smallest designator you target.
- [ ] The layout has been previewed at every data mask size you target.
- [ ] Text fits its box in every font it can end up in, including text the ECU sends later.
- [ ] Fonts, lines, pictures and labels are not shared between masks and designators that scale differently.
- [ ] Essential actions are on soft keys, not only on on-screen buttons.
- [ ] The firmware scales everything it sends at runtime.
- [ ] The pool has been loaded on the physical terminal.

## Terminals differ

The first three terminals were measured for #37. The two minimums are the
smallest sizes the standard allows: *Minimum VT2* up to VT5, *Minimum VT6* from
VT6.

| Terminal | VT version | Data mask | Designator | Touchscreen |
| --- | --- | --- | --- | --- |
| AgIsoVirtualTerminal | 4 | 480×480 | 60×60 | Yes |
| Müller BASIC Terminal | 3 | 400×400 | 120×80 | No |
| Amazone AMATRON 3 | 2 | 200×200 | 60×47 | No |
| Minimum VT2 | 2 | 200×200 | 60×32 | Unknown |
| Minimum VT6 | 6 | 480×480 | 60×60 | Unknown |

They are built into the designer. Add your own terminals in **Project →
Project Settings… → Terminals** or with `aitd terminal add`. Leave a capability
unknown when the terminal did not report it; reports then name the assumption.

## VT version

A terminal rejects the whole pool when it contains anything its VT version does
not define. The error it reports can be vague.

| Feature | Available |
| --- | --- |
| Auxiliary Function and Input Type 1 | VT2 only |
| Auxiliary Function and Input Type 2 (AUX-N) | From VT3 |
| Vertical middle and bottom justification | From VT4 |
| Proportional fonts, wrap on hyphen, UTF-16 strings | From VT4 |
| Button options for borders, transparency and disabling | From VT4 |
| Output List, Graphics Context, Window Mask, Key Group | From VT4 |
| Animation, macro IDs above 255 | From VT5 |
| Colour Palette, Graphic Data, Scaled Graphic | From VT6 |

Before VT4 there is no vertical justification. Text that should look vertically
centred needs a box as high as its text, placed at the centre. A full-height box
with middle justification does not work there.

## Scaling is the Working Set's job

The terminal does not resize a pool (ISO 11783-6 §4.6.16). A 480×480 layout on a
200×200 terminal shows only its top-left part. The Working Set reads the
terminal's mask size, designator size and fonts, and adapts the pool before or
after upload.

There is one exception: the terminal scales a **Picture Graphic** from its
*width* attribute. Change the width and leave the bitmap alone.

An adapted export does this for one terminal at a time:

| Property | Rule |
| --- | --- |
| Data and Alarm Mask contents | One factor: terminal mask ÷ reference mask |
| Key, Working Set and auxiliary designators | Separate horizontal and vertical factors |
| Positions | Scaled and truncated toward zero |
| Dimensions | Scaled; never less than one pixel unless they were zero |
| Fixed fonts | The largest supported size that fits the scaled size; never below 6×8 |
| Picture Graphics | Only the width changes |
| Button contents | Scaled into the face inside the border, which stays the same width |
| Macro commands | Positions, sizes, line widths and font sizes are scaled too |

Object IDs never change, so firmware with fixed IDs works with every variant.

**The adapted IOP does not scale what your firmware sends.** Positions, sizes and
font sizes in Change Child Position, Change Size, Change Font Attributes, Change
Attribute and Graphics Context commands need the same factors at runtime. The
exported `report.json` lists them under `scale`, and under `changes` the original
and adapted value of every property. Three cases need more than a factor:

- **Inside a button**, positions and sizes scale with the face: the button
  without its 4-pixel border. A 200×80 button that becomes 83×33 scales its
  contents by 75/192 and 25/72.
- **Moved text**: where middle or bottom justification was replaced, the box was
  also moved and made smaller. Add the same offset when the firmware moves it.
- **Fonts** take the best fitting size, as in the table above.

## Shared objects

A mask and a key scale by different factors. When both use the same Font
Attributes or label, that object may need two sizes at once. Export stops and
names both uses. Duplicate the object in the reference design and use one copy on
masks and the other in designators.

Separate Font and Line Attributes for masks and for designators avoid this from
the start.

## Text

- Fixed fonts take `characters × font width` by `lines × font height`. Leave
  room; scaled fonts jump between fixed sizes.
- 6×8 is the smallest font. Below about half of a 480×480 layout most text ends
  up there and no longer shrinks with its box.
- The ECU can change strings at runtime. Size the box for the longest text; the
  stored length of a String Variable is its capacity.
- Fill up every string with spaces to its longest text. A terminal can reject a
  Change String Value command that is longer than the stored string. VT4 and
  later can store text as UTF-16, two bytes per character, so a text that fits
  there can be too long for the 8-bit string on VT2 and VT3.
- Not every terminal supports every font size. Read Get Text Font Data and enter
  the result in the terminal's profile.
- VT2 and VT3 only have 8-bit character sets. Characters outside ISO 8859-1 or
  ISO 8859-15 cannot be exported to them.

## Designators

- Designators are not always square: 60×32 and 120×80 are wide, 60×47 and 60×60
  are nearly square. A title above a value suits square keys; a single line
  suits wide ones.
- Stretching one arrangement over both shapes rarely looks good. Preview each key
  at a square and a wide size.
- Working Set and auxiliary designators follow the same limits as keys.

## Terminals without a touchscreen

On-screen buttons still work there, but only through the terminal's navigation
keys. Operators expect to tap them and may think they are broken. Put essential
actions on soft keys and use buttons as an addition.

## One layout or two

One reference layout scaled to every terminal works when the sizes are close.
From 480×480 down to 200×200 it ends up in the smallest font. For that range make
a second, compact design with less on each mask, and choose between them in the
firmware by mask size.

## Automatic replacements

For VT2 and VT3 the adapted export replaces presentation the terminal cannot
show, and lists each replacement as exact or approximate:

| In the design | On VT2 and VT3 |
| --- | --- |
| Middle or bottom justification | The text box is moved and top justification used |
| Proportional font | The best fitting fixed font |
| Wrap on hyphen | Off |
| Hidden button borders | The terminal's normal border |
| Transparent button | The colour underneath, when there is exactly one |
| UTF-16 text | The font's 8-bit character set |

A replacement that would change behaviour, move a touch area or uncover another
colour is refused, and the finding says what to change. Objects, events and
commands that the terminal's VT version does not have (AUX-N on VT2, for
example), disabled buttons and real-time editing always need a change in the
design. The same goes for macros that set what the version does not define:
before VT4 no command can enable or disable a button, change its options, open an
input for editing or select a Cyrillic font.

## Checking a design

In the designer:

1. Select your target terminals under **Project → Project Settings… →
   Terminals**.
2. Open **Project → Terminal Compatibility** for the findings per terminal.
3. Switch the canvas to **Terminals** to compare masks and designators, unscaled
   and adapted.
4. Use **File → Export for Terminals…** for an IOP and a report per terminal.

With the CLI:

```bash
aitd terminal select "Müller BASIC Terminal" "Amazone AMATRON 3"
aitd validate --all-terminals
aitd preview --terminal "Amazone AMATRON 3" --mode unscaled --output unscaled.png
aitd preview --terminal "Amazone AMATRON 3" --output adapted.png
aitd preview --terminal "Minimum VT2" --designator "Start Key" --output key.png
aitd export terminals --output-dir build/terminals
```

`validate` exits with an error when a terminal cannot be served, so it fits in a
build. See the [CLI guide](cli.md).

## Test on the terminal

A clean report means the design follows the rules the designer knows. It does not
prove that a terminal accepts the pool. Terminals differ in fonts, colours,
memory, optional objects and firmware bugs. Load the pool on the physical
terminal, open every mask, and check the terminal's object pool error codes when
it refuses.
