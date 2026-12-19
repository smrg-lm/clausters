//! The host's methods over a widget's binding ([`crate::host::bind`]):
//! `/gui_bind`, and what a bound value writes.

use crate::host::Host;
use crate::host::bind::*;
use crate::host::diag;
use crate::host::protocol::int_arg;
use crate::host::protocol::{ClientId, GUI_BIND};
use clausters_core::wire::osc::OscType;
use serde_json::Value;

impl Host {
    /// `/gui_bind <id> "server" <addr> <prefix...>` -- forward this widget's value
    /// straight to the audio server on every change, bypassing the script (the
    /// low-latency interactive path). With no target (`/gui_bind <id>`) the
    /// binding is removed and the `/gui_event` path restored.
    pub(crate) fn on_bind(&mut self, args: &[OscType], from: ClientId) {
        let Some(id) = int_arg(args, 0) else {
            return diag::warn!("{from}: {GUI_BIND} needs an integer id");
        };
        // what a control writes is the parameter it shows
        let id = self.value_id(id);
        if args.len() <= 1 {
            if self.unbind(id) {
                diag::info!("{from}: {GUI_BIND} {id}: unbound (events restored)");
            } else {
                diag::warn!("{from}: {GUI_BIND} {id}: no binding to remove");
            }
            return;
        }
        let binding = match Binding::parse(&args[1..]) {
            Ok(b) => b,
            Err(e) => return diag::warn!("{from}: {GUI_BIND} {id}: {e}"),
        };
        if self.server.is_none() {
            diag::warn!(
                "{from}: {GUI_BIND} {id}: no audio server attached (--server); the \
                 binding will swallow the value but cannot forward it"
            );
        }
        diag::info!(
            "{from}: {GUI_BIND} {id} -> audio server {} {:?}",
            binding.addr,
            binding.prefix
        );
        self.bind(id, Some(binding));
    }

    /// Binds what widget or parameter `id` writes, or unbinds it.
    pub(crate) fn bind(&mut self, id: i32, binding: Option<Binding>) {
        let id = self.value_id(id);
        match binding {
            Some(binding) => self.bindings.insert(id, binding),
            None => self.bindings.remove(&id),
        };
        // a declared parameter's owner answers while it hears it
        if self.parameters.declared(id).is_some() {
            let answers = self.answers(id);
            self.parameters.set_answers(id, answers);
        }
    }

    fn unbind(&mut self, id: i32) -> bool {
        let bound = self.bindings.contains_key(&id);
        self.bind(id, None);
        bound
    }

    /// Forwards `widget_id`'s `value` to wherever it is bound, returning whether
    /// the binding handled it. When it returns `true` the caller must **not**
    /// also emit a `/gui_event` -- bypassing the script is the whole point. A
    /// widget bound to an audio server that is not attached still returns
    /// `true` (the value is swallowed, not sent to the script); the missing
    /// `--server` was already warned about at bind time.
    pub fn forward(&mut self, widget_id: i32, value: OscType) -> bool {
        self.forward_args(widget_id, vec![value])
    }

    /// [`forward`](Self::forward) for a **flat list** of values -- the edit-back
    /// payload of an editor widget (a `bpf`'s breakpoint list today, a drawn
    /// buffer region later): a bound editor sends `addr prefix... values...` to
    /// the audio server, bypassing the script exactly as a bound knob does.
    pub fn forward_args(&mut self, widget_id: i32, values: Vec<OscType>) -> bool {
        let Some(binding) = self.bindings.get(&self.value_id(widget_id)) else {
            return false;
        };
        // a question asked before this write is answered with what it replaces
        self.questions.wrote(&binding.addr, &binding.prefix);
        if let Some(server) = self.server.as_ref()
            && let Err(e) = server.send(binding.message_args(values))
        {
            diag::warn!("{GUI_BIND} {widget_id}: failed to forward to the audio server: {e}");
        }
        true
    }

    /// **What a set of `props` on `id` writes to the server**: the value of a
    /// declared parameter that is the server's, which a script writes as a
    /// hand does. `None` for a control of its own, where a set says only what
    /// it shows.
    pub(crate) fn written_to_server(
        &self,
        id: i32,
        props: &[(String, Value)],
    ) -> Option<Vec<OscType>> {
        let param = self.value_id(id);
        self.parameters.declared(param)?;
        self.bindings.get(&param)?;
        let key = if param == id {
            "value"
        } else {
            let root = self.registry.root_of(id)?;
            let widget = self.window_def(root)?.find(id)?;
            widget.kind.as_element()?.value_prop()?
        };
        let (_, value) = props.iter().rev().find(|(name, _)| name == key)?;
        match value {
            Value::Array(list) => list.iter().map(json_to_osc).collect(),
            one => Some(vec![json_to_osc(one)?]),
        }
    }

    /// Whether widget `id`, or the parameter it shows, currently has a binding
    /// (its value goes to the audio server, not the script).
    pub fn is_bound(&self, id: i32) -> bool {
        self.bindings.contains_key(&self.value_id(id))
    }
}
