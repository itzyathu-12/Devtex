use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Overview,
    Projects,
    SourceControl,
    Testing,
    Reports,
    Settings,
}

impl View {
    const ALL: [(Self, &'static str); 6] = [
        (Self::Overview, "Overview"),
        (Self::Projects, "Projects"),
        (Self::SourceControl, "Source control"),
        (Self::Testing, "Testing"),
        (Self::Reports, "Reports"),
        (Self::Settings, "Settings"),
    ];
}

struct DevtexApp {
    view: View,
    workspace_path: String,
    status: String,
}

impl Default for DevtexApp {
    fn default() -> Self {
        Self {
            view: View::Overview,
            workspace_path: String::new(),
            status: format!("DEVTEX {} · Native Rust UI prototype", devtex_core::VERSION),
        }
    }
}

impl eframe::App for DevtexApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("DEVTEX");
                ui.separator();
                ui.label("Native edition");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("v{}", devtex_core::VERSION));
                });
            });
        });

        egui::SidePanel::left("navigation")
            .resizable(false)
            .default_width(176.0)
            .show(ctx, |ui| {
                ui.add_space(12.0);
                for (view, label) in View::ALL {
                    if ui.selectable_label(self.view == view, label).clicked() {
                        self.view = view;
                    }
                }
                ui.add_space(16.0);
                ui.separator();
                ui.label("Workspace");
                ui.label(if self.workspace_path.is_empty() {
                    "No workspace selected"
                } else {
                    self.workspace_path.as_str()
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(12.0);
            match self.view {
                View::Overview => {
                    ui.heading("Developer workspace");
                    ui.label("Build, inspect, test, and improve software.");
                    ui.add_space(18.0);
                    ui.group(|ui| {
                        ui.heading("Native Rust migration");
                        ui.label("This application is the native Rust UI foundation.");
                        ui.label("Feature modules are being moved into devtex-core before legacy runtimes are retired.");
                    });
                    ui.add_space(18.0);
                    ui.heading("Open a workspace");
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut self.workspace_path);
                        if ui.button("Inspect").clicked() {
                            match devtex_core::inspect_workspace(&self.workspace_path) {
                                Ok(info) => {
                                    self.status = format!("Workspace ready: {}", info.root.display());
                                }
                                Err(error) => {
                                    self.status = format!("Could not open workspace: {error}");
                                }
                            }
                        }
                    });
                    if !self.workspace_path.is_empty() {
                        ui.label("The path is inspected locally; no files are changed.");
                    }
                }
                View::Projects => {
                    ui.heading("Projects");
                    ui.label("Project registration and persistence are not yet ported to the native UI.");
                }
                View::SourceControl => {
                    ui.heading("Source control");
                    ui.label("The shared Rust Git service is the migration target.");
                    if !self.workspace_path.is_empty() && ui.button("Refresh Git status").clicked() {
                        self.status = match devtex_core::git_status(&self.workspace_path) {
                            Ok(status) => status,
                            Err(error) => format!("Git status failed: {error}"),
                        };
                    }
                }
                View::Testing => {
                    ui.heading("Testing");
                    ui.label("The testing engine will be connected after its execution and safety boundaries are ported.");
                }
                View::Reports => {
                    ui.heading("Reports");
                    ui.label("Analysis and report generation are not yet ported.");
                }
                View::Settings => {
                    ui.heading("Settings");
                    ui.label("Provider credentials and preferences will use the shared secure Rust services.");
                    ui.label("No API keys are requested or stored by this prototype.");
                }
            }
        });

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.small(&self.status);
            });
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([800.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "DEVTEX",
        options,
        Box::new(|_creation_context| Ok(Box::<DevtexApp>::default())),
    )
}
