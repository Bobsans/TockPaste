use eframe::egui::{FullOutput, Plugin, RawInput, Vec2, ViewportCommand, ViewportId};

// Some Budgie launchers put the Wayland socket name in DISPLAY. Ask the
// user manager for the X display only if it belongs to this labwc session.
fn session_display<'a>(values: &'a str, socket: &str, pid: &str) -> Option<&'a str> {
    let mut lines = values.lines();
    let display = lines.next()?;
    display.strip_prefix(':')?.parse::<u16>().ok()?;
    (lines.next()? == socket && lines.next()? == pid && lines.next().is_none()).then_some(display)
}

pub(super) fn restore_xwayland_display() {
    use std::{env, os::unix::process::CommandExt, process::Command};

    let (Ok(socket), Ok(pid)) = (env::var("WAYLAND_DISPLAY"), env::var("LABWC_PID")) else {
        return;
    };
    if !socket.starts_with("wayland-")
        || env::var("DISPLAY").as_deref() != Ok(socket.as_str())
        || pid.parse::<u32>().is_err()
    {
        return;
    }
    let Ok(output) = Command::new("systemd-run")
        .args([
            "--user",
            "--quiet",
            "--wait",
            "--pipe",
            "--collect",
            "/usr/bin/printenv",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "LABWC_PID",
        ])
        .output()
    else {
        return;
    };
    if output.status.success()
        && let Ok(values) = std::str::from_utf8(&output.stdout)
        && let Some(display) = session_display(values, &socket, &pid)
        && x11rb::connect(Some(display)).is_ok()
        && let Ok(exe) = env::current_exe()
    {
        // winit and arboard both use DISPLAY. Re-exec once instead of mutating
        // the environment of the running process after D-Bus started threads.
        let _ = Command::new(exe)
            .args(env::args_os().skip(1))
            .env("DISPLAY", display)
            .exec();
    }
}

// winit ignores Focus and Minimized(false) on Wayland. GNOME may turn an
// activation request without a seat serial into a notification. Remap the
// native toplevel on an explicit restore, keeping the egui state and vault.
#[derive(Default)]
pub(super) struct RestoreWindow {
    size: Option<Vec2>,
    maximized: bool,
    focused: bool,
    generation: bool,
}

impl Plugin for RestoreWindow {
    fn debug_name(&self) -> &'static str {
        "TockPaste Wayland restore"
    }

    fn input_hook(&mut self, input: &mut RawInput) {
        if input.viewport_id == ViewportId::ROOT {
            self.focused = input.focused;
            self.maximized = input.viewport().maximized.unwrap_or(false);
            if !self.maximized
                && let Some(rect) = input.screen_rect
                && rect.is_positive()
            {
                self.size = Some(rect.size());
            }
        }
    }

    fn output_hook(&mut self, output: &mut FullOutput) {
        let Some(root) = output.viewport_output.get_mut(&ViewportId::ROOT) else {
            return;
        };
        if self.focused || !root.commands.contains(&ViewportCommand::Minimized(false)) {
            return;
        }
        // eframe recreates a surface when a creation-only builder field changes.
        // The native shadow flag is ignored by Wayland (we draw the shadow).
        self.generation = !self.generation;
        root.builder.has_shadow = Some(self.generation);
        root.builder.visible = Some(true);
        root.builder.active = Some(true);
        root.builder.maximized = Some(self.maximized);
        root.builder.inner_size = self.size;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_accepts_the_same_compositors_local_display() {
        let output = ":12\nwayland-1\n205\n";
        assert_eq!(session_display(output, "wayland-1", "205"), Some(":12"));
        assert_eq!(session_display(output, "wayland-0", "205"), None);
        assert_eq!(session_display(output, "wayland-1", "206"), None);
        assert_eq!(
            session_display("host:0\nwayland-1\n205\n", "wayland-1", "205"),
            None
        );
    }
    #[test]
    fn remaps_only_on_explicit_restore_and_preserves_size() {
        let ctx = eframe::egui::Context::default();
        ctx.add_plugin(RestoreWindow::default());
        let mut builder = eframe::egui::ViewportBuilder::default();
        for restore in [false, true, false, true] {
            let input = RawInput {
                focused: false,
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    Default::default(),
                    Vec2::new(905.0, 650.0),
                )),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |root_ui| {
                let ctx = &root_ui.ctx().clone();
                if restore {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false))
                }
            });
            let (_, remapped) =
                builder.patch(output.viewport_output[&ViewportId::ROOT].builder.clone());
            assert_eq!(remapped, restore);
            if restore {
                assert_eq!(builder.inner_size, Some(Vec2::new(905.0, 650.0)));
            }
        }
    }
}
