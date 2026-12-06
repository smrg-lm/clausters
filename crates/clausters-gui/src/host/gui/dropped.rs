//! **Files dragged in from the desktop**: winit's drag of a set of files,
//! made the front's carry from outside ([`crate::host::front::outside`]).
//!
//! The drag enters a window with no paths: they are asked for as a list of
//! `file:` URIs and arrive later, read as paths. Meanwhile and after, each
//! position names the window under the pointer -- for a shell, the pane
//! there, in its own pixels -- and the platform is told whether an element
//! there takes what is carried, so its pointer says whether a drop would do
//! anything. Let go, it is dropped there; left, it is let go of.

use winit::data_transfer::TypeHint;
use winit::dpi::PhysicalPosition;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, DndAction};
use winit::window::WindowId;

use super::app::App;
use crate::host::front::dock::Docked;
use crate::host::front::outside::{self, Outsider};

impl App {
    /// **What the platform said of a drag into window `window_id`**, if
    /// `event` is that: answers whether it was.
    pub(super) fn drag_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window_id: WindowId,
        event: &WindowEvent,
    ) -> bool {
        match event {
            WindowEvent::DragEntered { id, position } => {
                self.outside_entered();
                self.dragged_in = Some(*id);
                if let Err(e) = event_loop.fetch_data_transfer(*id, &TypeHint::UriList) {
                    tracing::debug!("a drag in carries no files to read: {e}");
                }
                // taken until what it carries is known
                let _ = event_loop.set_valid_dnd_actions(*id, &[DndAction::Copy]);
                if let Some(position) = position {
                    self.dragged_to(event_loop, window_id, *position);
                }
            }
            WindowEvent::DragPosition { position, .. } => {
                self.dragged_to(event_loop, window_id, *position);
            }
            WindowEvent::DataTransferReceived { id, value, .. } if self.dragged_in == Some(*id) => {
                match value.try_as_uris() {
                    Ok(uris) => {
                        let paths: Vec<String> = uris.iter().filter_map(|u| file_path(u)).collect();
                        let taken = self.outside_items(outside::files(paths));
                        let actions: &[DndAction] = if taken { &[DndAction::Copy] } else { &[] };
                        let _ = event_loop.set_valid_dnd_actions(*id, actions);
                    }
                    Err(e) => tracing::debug!("the files of a drag in were not read: {e}"),
                }
            }
            WindowEvent::DragDropped { .. } => {
                self.outside_dropped();
                self.dragged_in = None;
            }
            WindowEvent::DragLeft { .. } => {
                self.outside_left();
                self.dragged_in = None;
            }
            _ => return false,
        }
        true
    }

    /// **The drag is at `position` of window `window_id`**: handed to the
    /// window or the pane there, and the platform told whether it is taken.
    fn dragged_to(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window_id: WindowId,
        position: PhysicalPosition<f64>,
    ) {
        let (x, y) = (position.x, position.y);
        let at = match self.shell_of(window_id) {
            Some(which) => self.shell_carried_at(which, (x, y)),
            None => self
                .by_winit
                .get(&window_id)
                .map(|&def| (def, (x, y), None)),
        };
        let taken = self.outside_at(at);
        if let Some(id) = self.dragged_in {
            let actions: &[DndAction] = if taken || !self.outside.knows() {
                &[DndAction::Copy]
            } else {
                &[]
            };
            let _ = event_loop.set_valid_dnd_actions(id, actions);
        }
    }
}

/// **The path a `file:` URI names**, its escapes read; `None` for another
/// scheme. The host, if any, is the machine's own.
fn file_path(uri: &str) -> Option<String> {
    let rest = uri.trim().strip_prefix("file://")?;
    // `file:///home/...` or `file://localhost/home/...`
    let path = &rest[rest.find('/')?..];
    let path = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    // `/C:/Users/...` is `C:/Users/...` on Windows
    let path = match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => path[1..].to_string(),
        _ => path.into_owned(),
    };
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::file_path;

    #[test]
    fn a_file_uri_is_read_as_its_path() {
        assert_eq!(
            file_path("file:///home/me/a%20take.wav").as_deref(),
            Some("/home/me/a take.wav")
        );
        assert_eq!(
            file_path("file://localhost/tmp/x.mid").as_deref(),
            Some("/tmp/x.mid")
        );
        assert_eq!(
            file_path("file:///C:/Users/me/x.wav").as_deref(),
            Some("C:/Users/me/x.wav")
        );
        assert_eq!(
            file_path("file:///home/me/%C3%B1and%C3%BA.wav").as_deref(),
            Some("/home/me/\u{f1}and\u{fa}.wav")
        );
        assert_eq!(file_path("https://example.org/x.wav"), None);
    }
}
