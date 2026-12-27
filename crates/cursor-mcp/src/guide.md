# Drawing cursors

## How to work
1. Agree on a style with the user in a sentence or two: shape, colours, mood.
2. create_package, then draw only arrow, link and text. Look at them with view_package.
3. Fix what is wrong. Judge the small copies: that is the size people really see.
4. Draw the rest in the same style, a few states per call, and look again.
5. Call finish_iteration when you would be happy to show it. Then tell the user what is
   new, ask what to change, and wait. They compare iterations in the app.
6. Do what they ask as the next iteration. Change only that, unless they want more.

To offer choices, add variants (add_variant), and let the user pick one in the app.
For a dark edition, add a variant and draw into it with the colours in `defs` changed;
recolor suits smaller shifts, and packages you didn't draw.
To change an earlier drawing, get it with get_drawing, edit that, and draw it again.
Don't start over unless asked. If get_drawing has nothing, you didn't draw that cursor: it
came with the package or the user made it. recolor can change its colours as it is. For any
other change you have to draw it anew, so look closely with view_package and stay near to
it, and tell the user. What they had is kept as "Before Claude".

## The canvas
- A square, 32 wide unless you set `canvas`. x goes right, y goes down.
- `svg` holds only the shapes, without the <svg> tag. Paths, gradients, masks, groups,
  transforms and blur filters work. Text and linked images don't.
- `defs` is what goes inside a <defs>, shared by every frame: gradients, clip paths, and
  shapes with an id. A shape there only shows where you <use href="#id"/> it.
- It is drawn separately at 32, 48, 64, 96 and 128 pixels, so it stays sharp.
- For pixel art use `pixels` and `palette` instead: 32 rows of 32 characters, where "."
  is see-through. It is enlarged with hard edges.

## What makes a good cursor
- It must show on any background: a light body with a dark outline or the other way
  round. About 1 to 1.5 units of outline on a 32 canvas.
- Leave the outline room: nothing should touch the canvas edge except the hotspot's tip.
- Simple shapes with few details. Anything thinner than 1 unit disappears.
- Don't fill the canvas. A normal arrow is about 12 wide and 19 high, from the top left.
- All states share one outline width, corner style, palette and light direction.

## States and their hotspots, on a 32 canvas
| state | shows | hotspot |
|---|---|---|
| arrow | normal pointer | its tip, near 1,1 |
| link | hand pointing up | fingertip, near 11,2 |
| text | I-beam, thin and tall | centre, 16,16 |
| wait | busy, animated | centre |
| app_starting | arrow with a small busy sign at the lower right, animated | as arrow |
| size_we, size_ns | double arrows, left-right and up-down | centre |
| size_nwse | double arrow from top left to bottom right | centre |
| size_nesw | double arrow from top right to bottom left | centre |
| move | arrows in four directions | centre |
| unavailable | circle with a slash | centre |
| crosshair | thin precise cross | centre |
| help | arrow with a question mark | as arrow |
| pen | pen for handwriting | its nib |
| up_arrow | arrow pointing up | its tip |
| pin | link hand with a map pin | as link |
| person | link hand with a person | as link |

## Animation
- 8 to 24 frames of 40 to 100 ms. The last must lead into the first without a jump.
- Spinners: turn one shape with transform="rotate(ANGLE 16 16)".

## Trying the outline trick
Draw the shape twice: first with a thick dark stroke (stroke-linejoin="round"), then the
light fill on top. For an arrow:
`<path d="M2 2V19L6.5 15L9.5 22L13 20.5L10 14H16Z" fill="#fff" stroke="#111"
stroke-width="1.5" stroke-linejoin="round"/>`
