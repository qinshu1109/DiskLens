---
name: "PROJECT NAME"
description: "Windows disk analysis and safe cleanup workspace"
colors:
  primary: "#3478F6"
  primary-hover: "#2867D8"
  background: "#F3F5F7"
  surface: "#FFFFFF"
  text: "#172033"
  text-muted: "#5F6B7A"
  border: "#DDE3EA"
  selected: "#EDF4FF"
  success: "#218653"
  warning: "#B66200"
  danger: "#C23535"
typography:
  title:
    fontFamily: "Segoe UI Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 600
    lineHeight: 1.35
  body:
    fontFamily: "Segoe UI Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.45
  label:
    fontFamily: "Segoe UI Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 500
    lineHeight: 1.3
rounded:
  sm: "6px"
  md: "8px"
  lg: "12px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.surface}"
    rounded: "{rounded.md}"
    padding: "9px 16px"
  input:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    rounded: "{rounded.md}"
    padding: "9px 12px"
---

# Design System: PROJECT NAME

## 1. Overview

**Creative North Star: "The Quiet Windows Inspector"**

A restrained, information-dense desktop utility designed for deliberate inspection under ordinary office lighting. The table is the main work surface, the inspector is contextual, and the bottom bar appears only when the user has made a cleanup selection. The visual system rejects dashboard theatrics and lets familiar controls disappear into the task.

**Key Characteristics:** one cool-neutral background, white working surfaces, one blue accent, compact system typography, fixed-height rows, shallow elevation, and explicit state language.

## 2. Colors

The palette is cool, restrained, and semantic; blue is reserved for the current selection, focus, and primary action.

### Primary
- **Windows Action Blue** (`#3478F6`): scan, save, active tab, selected checkbox, and the final recycle action.

### Neutral
- **Workspace Gray** (`#F3F5F7`): app background and separators between working regions.
- **Panel White** (`#FFFFFF`): toolbar, capacity strip, table, inspector, and modal.
- **Ink** (`#172033`): primary text and numbers.
- **Muted Slate** (`#5F6B7A`): paths, metadata, placeholders, and secondary labels.
- **Quiet Border** (`#DDE3EA`): low-contrast dividers and form boundaries.

**The One Blue Rule.** Do not assign random colors to directories or usage bars.

## 3. Typography

**Display Font:** Segoe UI Variable (Segoe UI and system sans fallback)
**Body Font:** Segoe UI Variable (Segoe UI and system sans fallback)

**Character:** Native, compact, and highly legible. Weight and alignment carry hierarchy; the interface does not use a display face.

### Hierarchy
- **Title** (600, 16px, 1.35): brand, modal title, selected directory name.
- **Body** (400, 14px, 1.45): table values, advice, help copy.
- **Label** (500, 13px, 1.3): headers, tabs, controls, compact metadata.
- **Data** (600, tabular numerals): capacity and reclaimed-space values.

**The Stable Scale Rule.** Product type sizes are fixed; they do not use fluid display scaling.

## 4. Elevation

The application is flat by default. Borders and background layers establish structure. Only the settings/preview modal uses a compact structural shadow (`0 8px 24px rgba(23, 32, 51, 0.14)`) without pairing it with a decorative heavy border.

## 5. Components

### Buttons
- **Shape:** 8px radius; at least 32px high on desktop and 44px for coarse pointers.
- **Primary:** blue fill, white text, 9px × 16px padding.
- **Hover / Focus:** darker blue on hover; 2px visible blue focus ring with 2px offset.
- **Ghost:** transparent at rest, pale gray/blue on hover or selected.

### Chips
- **Style:** small tinted background plus explicit text; status never relies on hue alone.

### Cards / Containers
- **Corner Style:** 8px for panels, 12px for modal.
- **Background:** white on workspace gray.
- **Shadow Strategy:** flat except modal.
- **Border:** one low-contrast 1px perimeter or divider, never colored side stripes.

### Inputs / Fields
- **Style:** white fill, quiet 1px border, 8px radius, persistent label above.
- **Focus:** blue border and visible focus ring.
- **Error / Disabled:** explanatory text plus semantic color; disabled controls retain readable contrast.

### Navigation
- Top toolbar and two inspector tabs only. Active tabs use blue text and a 2px bottom indicator.

### Directory Table
- Fixed 54px rows, sticky header, native scrolling, virtualized body, blue monochrome usage bars, pale blue current row, and ellipsis for long paths with full accessible labels.

## 6. Do's and Don'ts

### Do:
- **Do** preserve roughly 65% table / 35% inspector at 1536×960.
- **Do** collapse secondary table columns before compressing the inspector at 1280×720.
- **Do** render loading, empty, failure, AI-unconfigured, AI-request, cleanup-success, and partial-failure states.
- **Do** use `#3478F6` only for primary action and selection state.

### Don't:
- **Don't** use the original pink theme or retro three-column layout.
- **Don't** use circular charts, treemaps, dashboard card matrices, or a complex left navigation.
- **Don't** use glassmorphism, gradients, glow, 3D icons, decorative motion, or custom scrollbars.
- **Don't** allow AI advice to execute deletion or visually override a protected-path block.
- **Don't** add colored side-stripe borders, gradient text, or oversized rounded containers.

