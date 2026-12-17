

- ✅ **A page asks for more animation frames than it draws** *(2026-12-14,
  the measurement that opened the review of the renderer's cost)*. Playing
  with the mixer open in the editor's page, about 80 animation frames a
  second were asked for and 47 drawn, and encoding cost more than building
  (96 ms against 67 in three seconds). Natively the same window draws
  sixty frames a second for thirty ticks, which is the display pacing a
  playhead, by design. **What it takes:** the page's trace, to say who
  asks for the frames nothing draws (each pane's canvas and the dock
  asking apart, the display pacing asking beside the tick), and the draws
  and bindings a frame makes counted, since each is a call into WebGL.
  **Fixed 2026-12-16.** Each ask of winit's in a page cancels the animation
  frame the canvas waits for and requests another, and a dock's panes
  share its canvas, so a tick in which several panes and the dock asked
  made as many requests for one frame. A canvas is now asked once until
  its frame is drawn (`web::canvas::ask`, answered where every event of the
  page's canvases comes in). Measured in headless Chrome over the
  multitrack with its mixer, four takes playing, 5 s after it settled:
  81 to 86 requests a second for 52 to 56 frames, 30 of them cancelled,
  became 58 requests for 58 frames, none cancelled.
