# Threadline design
Idea: what Claude knows is one thread through time. Each memory is a knot on it. The logo is that thread: one pink loop.
The page mark, the favicon (both drawn inside app/ui.html) and the program icon (app/icon.ico) are all drawn from it.

- Signature: the threadline at the top of Memories (one knot per memory, oldest to newest, click to jump) and the same thread
  running down the list. Sure = solid thread and filled knot; unsure = dashed thread, open knot; forgotten = faded.
  A memory's story (learned, confirmed, changed) is its own short thread.
  The top thread always fits the width and never scrolls: knots move closer, shrink from 28px to 18px, then wrap onto another row.
- Colour (light / dark): ground #f4f4f5 / #151517; surface #ffffff / #1e1e22; raised #ffffff / #28282e; ink #1c1c1f / #ececef;
  soft ink #4f4f57 / #b3b3bb; faint ink #66666f / #9c9ca6; edge #8a8a93 / #6f6f78; lines are ink at 12% (light) or 14% (dark).
- Logo pink (the thread, knots, filled buttons): #d23366 / #ee5b88. Pink text and links: #b8235a / #ff8fb3 (for small-text contrast).
  Focus ring: ink (#1c1c1f / #ececef). Highlight behind a quote: #f9d5e1 / #5a2a3d.
  Unsure (amber) #855400 / #efc16a; on (green) #17695a / #76d5ba; warn (delete) #a3261e / #ff9b8f.
- Shape: the thread has smooth, even strokes and round caps. Buttons are pills, fields have 14px corners.
- Type: Sitka (built into Windows) for headings and for the memories themselves; Familjen Grotesk (bundled) for controls.
  Scale 15 / 17 / 20 / 26 / 36. No all-caps labels, no dot-separated meta lines.
- Layout: desktop = left rail (logo and name with the light/dark icon, Add a memory, the places, a quiet line at the bottom) + one
  page that fills the window: memories, questions and projects in one or two columns as the width allows (check at 2560px too). Search is an icon by the heading, on every page. It opens a round field over the
  blurred page; what it finds is listed just below, and the field never moves. Words first, then similar ideas, then forgotten notes. 700px and narrower: name on top, bottom bar.
- A memory at rest is only its sentence, with room around it, in one or two columns. One press on the row opens the whole story with Change and
  Forget this; nothing inside it needs another press.
- Choice menus open beside the dialog and scroll. Edge misses the mouse wheel there, so app/ui.html moves the list itself (see .opts).
- Code helper is optional: its place is in the menu only when installed. It is explained in everyday words; "Serena" is named once,
  at the bottom.
- Motion: only answers a person's action; nothing loops or plays by itself (sole exception: a switch that is still working).
  Tokens: --quick 120ms (hover, press, colour), --calm 200ms (enter, dialogs), --travel 280ms (something moves or resizes).
  Exits are shorter than entrances (about 130ms). Curves: --out for enter, exit and feedback; --glide for things already on screen.
  Press is scale(.97). Entrances start at scale .97 or 8px away at most, never from 0. No bounce beyond a knot's small tie.
  Typing (search) is never animated. No action waits for an animation. Everything can be interrupted midway.
  Selected = a quiet neutral surface that glides, never a coloured side line.
  Reduced motion: only fades and colour changes stay. Script motion goes through move(), fold() and swap() in app/ui.html.
- Words: write for someone who does not program. Say what happens. "Code helper (Serena)", "This project", never "MCP", "scope", "server".
