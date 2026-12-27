# Design

Novilune is a calm tool for a task people fear a little: deleting files.
Everything on screen either says what will happen or gets out of the way.

## The moon

The lit part of the disc is the share of the junk that is selected.
It orbits while looking, follows the checkboxes, and wanes while cleaning, shedding dust as files go.
When a cleaning leaves nothing selected, the sun passes behind it: one diamond flash, then the corona of a total eclipse.
While something permanent waits for an answer, the moon turns to copper, as in a lunar eclipse.
The pointer over the disc leans the sunlight, so the craters answer.

It is drawn by `moon.rs` and `sky.rs`, not by images, so every phase is real light on the same relief.
There is one sky, on the clean page; the mark beside "Clean" in the sidebar repeats its phase on the others.
Stars come out only as the moon goes dark.
No nebulae, no planets, no space decoration on other pages.

## Light as quantity

Light always measures something.
The thread of light under a row is as long as the item is large within its group, and drains while the item is cleaned.
It never crosses the words with a visible edge.
A tile on the disk map is brighter the larger it is.
A bar in the history is split by group, the largest first and brightest.
Decoration that measures nothing does not go in.

## Motion

- Springs for what the user drives: `SNAP` for controls, `FLOW` for quantities.
- Rows arrive one after the other after a scan, never while scrolling.
- Digits roll to a new value; those that did not change stay still.
- The disk map flies into the folder that was opened and back out of it.
- A page opened with a shortcut appears at once; one opened with the pointer rises 12 px.
- The app follows the animation setting of Windows, with an override in Settings. Without motion, every state is reached at once and looks the same.

## Tokens

All in `crates/app/src/theme.rs`.

- **Color:** near-black background (`#0B0B0C`), warm lunar grays, one bright tone.
  Moonlight (`#ECE8DF`) marks what can be acted on and what is selected.
  Copper (`#E3A27F`), the color of an eclipse, marks only what cannot be undone.
  Red is only for failures.
- **Type:** Geist, regular and medium, at 12, 13, 14 and 18 px, plus one number per screen in Light at 60 px.
  Numbers use tabular figures; the unit is a step quieter than the value.
- **Radius:** 8 px for controls and rows, 16 px for dialogs.
- **Hover and selection:** white at low opacity, never a fixed gray.

## Layout

- Every list row is 46 px, and checkbox, status and size sit in fixed lanes, so they line up on every row.
- The column of the moon narrows before the list does.
- One primary button per page. While something selected is left after a cleaning, it offers that; otherwise it steps back.
- What cannot be ticked shows why in the place of its box: a shield, a tick, or a stop sign for what the user asked never to clean.
- The permanent question opens over the list, so the copper moon stays in sight.
- A page title carries its state in the line below, instead of cards with totals.

## Words

- English and Brazilian Portuguese side by side in the code, through `Session::tr`.
- Say what happens to the user, not to the system: "downloads again", "rebuilds itself", "permanent".
- A cleaning that was stopped or failed never says "clean". It says what is left.
- No exclamation marks and no scare words.
