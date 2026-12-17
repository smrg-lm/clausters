

- ✅ **The dock composes again what did not change** *(2026-12-14,
  reviewing the renderer's cost)*. On every frame any pane draws, the dock
  builds its chrome and floats (`front::dock::picture`), uploads them, and
  makes a binding for every pane (`Composer::compose`, `Copier::bind`, a
  bind group a pane a frame), then copies every pane into its surface. The
  copies stay (a surface keeps nothing past a present); the rest follows
  what moved. **What it takes:** the chrome built and uploaded when it
  changed, and a pane's binding kept while its texture is the same one.
  **Fixed 2026-12-16.** The chrome and each float are uploaded only when
  their vertices or the surface changed (`Painter::upload_changed`, which
  keeps what it uploaded last); the panes' and the dialog layers' shifts
  are slots of one buffer written when one moved (`Shifts`, the kept
  picture's), and each slot's binding is kept while it copies the same
  texture. The copies of the panes into the surface stay, since a surface
  keeps nothing past a present.
