# Design System (taken from the live CSS)

## Colors
| Token | Value | Use |
|---|---|---|
| page background | `#000000` | window |
| `--bg` | `#181818` | app frame |
| panel | `#060606` | message list, composer |
| side panel | gradient `#181818 → #0A0A0A → #000` | rooms / users |
| `--border` | `#888888BB` | panel borders |
| `--hbord` | `#AAAAAA` | inner border of message area, focus |
| `--fg` | `gainsboro #DCDCDC` | text |
| muted | `#888888` | default username, activity text |
| header bar | gradient `#333 → #000` | panel titles, room header |
| button | gradient `#222 → #000`, inset `#444` glow | room/user buttons |
| hover | `#FFFFFF` bg / `#000` text | every button |
| active | `#AAAAAA` bg | pressed |
| danger hover | `#FF0000` / active `#AA0000` | destructive buttons |
| online / away | `#1AA000` / `#A0A000` | status dots |
| announcement | `#E4BA00` bold, 1.6em | type 2 |
| error | `#FF0000` | type 1 |
| MOTD | `#B1B1B1` | type 4 |
| role marks | admin `#800`, mod `#080` 2px bar before name; user-button gradients `#400`/`#040`/`#222` → `#000` | roles |
| role banners | admin `#8b0000 → #3b1010`, mod `#008b00 → #103b10` | profile |
| unread bar | dashed `#800` | unread separator |
| mention of me | `#FFF` bg, `#000` text | mentions |

## Typography
- Body: system monospace, 13px.
- Headings and composer buttons: **F25 Bank Printer** (`/static/F25_Bank_Printer.ttf`), uppercase.
- SEND label: 1.3rem, letter-spacing 6px, vertically stretched ×2.

## Layout
- Grid: 16rem | 1fr | 16rem columns, 1rem gap, 16px/24px padding; composer row 9rem
  (one line when read-only or banned). Optional 4:3 frame with dimmed banner art on both sides.
- Borders 1px, radius 2px; panel shadow `2px 2px 4px #0008, 8px 8px 3px #0006`.
- Panel titles centered, uppercase, dotted `#888` bottom border.
- Room button: name, then a smaller "N people are here" line; selected = `#AAA` border + bold.
- User button: square avatar (1px `#414141` border), name, status dot + text.

## Native mapping (Iced)
`crates/app/src/theme.rs` holds every value above as constants, and `widgets.rs` builds the
reusable pieces (panel, title bar, chrome button, room button, user button, message line,
dialog frame). Gradients use Iced's linear gradients; CSS-only effects that Iced can't draw
(outer glow, `scale(1,2)` text) are approximated and listed here:
- SEND label: drawn at larger size instead of vertically stretched.
- Panel drop shadows: Iced `Shadow` with the same offsets.
- Scrollbar: thin `#AAA`-bordered rail, simplified.
