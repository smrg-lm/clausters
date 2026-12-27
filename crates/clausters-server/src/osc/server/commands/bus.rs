//! `/bus_*`: reading and writing control buses.
//!
//! Commands over one shape -- a value, a range, or a fill -- all of them
//! writing the shared atomics directly rather than going through the engine's
//! command FIFO, because a control bus is exactly the state both threads may
//! touch. The audio-side `/bus_tap` family lives in [`super::super::streams`].
//!
//! They differ only in how the arguments are grouped, so what varies is the
//! reading and not the work: each one reads through [`Args`] and every refusal
//! comes back through [`OscServer::attempt`].

use super::super::*;

impl OscServer {
    /// `/bus_set`, `/bus_setRange` and `/bus_fill`: control buses are shared
    /// atomics, so this writes them directly with no engine round-trip, once
    /// the whole message has been read ([`CmdTranslator::bus_writes`]).
    pub(in crate::osc::server) fn handle_bus_write(&mut self, msg: &OscMessage) -> Answer {
        for (index, value) in self.translator.bus_writes(msg)? {
            self.handle.control_buses().set(index, value);
        }
        Ok(())
    }

    /// `/bus_get busIndex ...`: replies `/bus_get.reply` with (busIndex, value)
    /// pairs.
    pub(in crate::osc::server) fn handle_bus_get(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let mut out = Vec::with_capacity(args.len() * 2);
        while !args.is_empty() {
            let index = args.index()?;
            self.translator.control_bus_range(index, 1)?;
            out.push(OscType::Int(index as i32));
            out.push(OscType::Float(self.handle.control_buses().get(index)));
        }
        self.reply(from, "/bus_get.reply", out);
        Ok(())
    }

    /// `/bus_getRange busIndex numBuses ...`: replies `/bus_getRange.reply` with
    /// each requested range expanded to `(busIndex, numBuses, val0, val1, ...)`.
    pub(in crate::osc::server) fn handle_bus_get_range(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        args.expect_groups_of(2, "(busIndex, numBuses) pairs")?;
        let mut out = Vec::new();
        while !args.is_empty() {
            let (base, count) = (args.index()?, args.index()?);
            out.push(OscType::Int(base as i32));
            out.push(OscType::Int(count as i32));
            for index in self.translator.control_bus_range(base, count)? {
                out.push(OscType::Float(self.handle.control_buses().get(index)));
            }
        }
        self.reply(from, "/bus_getRange.reply", out);
        Ok(())
    }
}
