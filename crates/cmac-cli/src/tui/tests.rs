use super::*;
use cmac_core::app::IgnoreList;
use cmac_core::domain::{
    AccessStatus, Category, CleanPlan, Disk, DoctorCheck, DoctorReport, FileId, Memory, Node,
    NodeKind, PlanItem, Risk, ScanReport, StatusReport, Tool, ToolsReport, Trashed, UndoItem,
    UndoPlan, Via,
};
use cmac_core::rules::tools::PACKAGE;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::time::{Duration, UNIX_EPOCH};

use crate::picker::{NoopActions, Picker};

fn dash() -> Dashboard {
    let (tx, _rx) = mpsc::channel();
    let mut d = Dashboard::new(PathBuf::from("/Users/me"), Vec::new(), Config::default(), tx);
    d.status = LoadState::Ready(StatusTabState {
        report: StatusReport {
            disk: Some(Disk { total: 100_000, free: 40_000, available: Some(50_000) }),
            volumes: Vec::new(),
            memory: Some(Memory { total: 16 * (1 << 30), free_percent: Some(50), swap_used: Some(0) }),
            load: None,
            processes: Vec::new(),
            uptime: Some(Duration::from_secs(3600)),
            battery: None,
            safe_bytes: 5_000,
            trash_bytes: Some(1_000),
        },
        doctor: DoctorReport {
            full_disk_access: AccessStatus::Granted,
            terminal: Some("TestTerm".into()),
            checks: vec![DoctorCheck {
                id: "fda-trash".into(),
                group: "permissions",
                label: "Trash (~/.Trash)".into(),
                status: cmac_core::domain::CheckStatus::Ok,
                detail: "readable".into(),
                hint: None,
            }],
        },
        show_doctor: false,
    });
    d.clean = LoadState::Ready(build_clean_tab(
        CleanPlan {
            items: vec![PlanItem {
                id: "c-1".into(),
                category: Category {
                    id: "user-caches",
                    name: "App caches",
                    description: "",
                    risk: Risk::Safe,
                    hint: "Rebuilt automatically",
                },
                path: PathBuf::from("/Users/me/Library/Caches/com.foo"),
                size: 2_500,
                kind: NodeKind::Dir,
            }],
            skipped: Vec::new(),
        },
        Vec::new(),
        Box::new(NoopActions),
    ));
    d.scan = LoadState::Ready(build_scan_tab(
        PathBuf::from("/Users/me"),
        ScanReport {
            root: Node {
                path: PathBuf::from("/Users/me"),
                kind: NodeKind::Dir,
                size: 5_000,
                modified: None,
                children: vec![Node {
                    path: PathBuf::from("/Users/me/Downloads/big.dmg"),
                    kind: NodeKind::File,
                    size: 5_000,
                    modified: None,
                    children: vec![],
                }],
            },
            total_size: 5_000,
            files: 1,
            dirs: 1,
            largest_files: Vec::new(),
            issues: Vec::new(),
        },
        IgnoreList::default(),
        PathBuf::from("/Users/me"),
        Box::new(NoopActions),
    ));
    d.apps = LoadState::Ready(AppsTabState {
        apps: Vec::new(),
        apps_picker: Picker::new("Apps", vec![]),
        stage: AppsStage::PickingApps,
    });
    d.tools = LoadState::Ready(ToolsTabState {
        show_all: false,
        report: ToolsReport::default(),
        blocks: Vec::new(),
        ignore: IgnoreList::default(),
        shown: Vec::new(),
        tools_picker: Picker::new("Tools", vec![]),
        stage: ToolsStage::PickingTools,
    });
    d.undo = LoadState::Ready(build_undo_tab(
        UndoPlan {
            items: vec![UndoItem {
                id: "c-u1".into(),
                path: PathBuf::from("/Users/me/Downloads/old.dmg"),
                trashed: Trashed {
                    path: PathBuf::from("/Users/me/.Trash/old.dmg"),
                    id: Some(FileId { dev: 1, ino: 10 }),
                },
                category: "downloads".into(),
                size: 4_000,
                command: "clean".into(),
                removed_at: UNIX_EPOCH,
            }],
            skipped: Vec::new(),
        },
        Box::new(NoopActions),
    ));
    d
}

fn press(d: &mut Dashboard, code: KeyCode) -> bool {
    d.handle(KeyEvent::new(code, KeyModifiers::NONE))
}

#[test]
fn tabs_switch_and_search_blocks_global_hotkeys() {
    let mut d = dash();
    assert_eq!(d.tab, Tab::Status);
    assert!(!press(&mut d, KeyCode::Tab));
    assert_eq!(d.tab, Tab::Clean);
    assert!(!press(&mut d, KeyCode::BackTab));
    assert_eq!(d.tab, Tab::Status);
    assert!(!press(&mut d, KeyCode::Char('3')));
    assert_eq!(d.tab, Tab::Scan);

    // Search inside Scan must accept '1', 'r', and 'q' as query chars instead of switching/quitting.
    assert!(!press(&mut d, KeyCode::Char('/')));
    assert!(!press(&mut d, KeyCode::Char('1')));
    assert!(!press(&mut d, KeyCode::Char('q')));
    assert_eq!(d.tab, Tab::Scan);
    assert!(d.is_searching());
    assert!(!press(&mut d, KeyCode::Esc));
    assert!(!d.is_searching());

    // Pressing q outside search quits cleanly.
    assert!(press(&mut d, KeyCode::Char('q')));
}

#[test]
fn draws_all_tabs_and_handles_modals() {
    let mut d = dash();
    let mut terminal = Terminal::new(TestBackend::new(110, 24)).unwrap();

    for tab in Tab::ALL {
        d.tab = tab;
        terminal.draw(|f| d.draw(f)).unwrap();
    }

    // Status tab renders FDA summary and toggles details on `d`.
    d.tab = Tab::Status;
    press(&mut d, KeyCode::Char('d'));
    terminal.draw(|f| d.draw(f)).unwrap();
    let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Full Disk Access granted"), "{screen}");
    assert!(screen.contains("Trash (~/.Trash)"), "{screen}");

    // Clean tab selects item and opens YesNo modal on Enter; Esc cancels.
    d.tab = Tab::Clean;
    press(&mut d, KeyCode::Char(' '));
    press(&mut d, KeyCode::Enter);
    assert!(matches!(d.modal, Some(ConfirmModal::YesNo { .. })));
    terminal.draw(|f| d.draw(f)).unwrap();
    let modal_screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(modal_screen.contains("Move items to Trash"), "{modal_screen}");
    press(&mut d, KeyCode::Esc);
    assert!(d.modal.is_none());

    // Typed modal for package manager tool requires exact "uninstall".
    let tool = Tool {
        name: "ripgrep".into(),
        via: Via::Brew,
        version: None,
        paths: vec![PathBuf::from("/opt/homebrew/Cellar/ripgrep")],
        size: 100,
        data: Vec::new(),
        data_size: 0,
        requested: true,
        needed_by: Vec::new(),
        prefix: None,
        copies: 1,
        runs: Some(true),
    };
    let item = PlanItem {
        id: "c-pkg".into(),
        category: PACKAGE,
        path: PathBuf::from("/opt/homebrew/Cellar/ripgrep"),
        size: 100,
        kind: NodeKind::Dir,
    };
    let mut typed = modal_for_tools(
        &ToolsReport::default(),
        &[(tool, CleanPlan { items: vec![item.clone()], skipped: Vec::new() })],
        &[item],
        &[0],
    );
    for c in "uninst".chars() {
        assert!(matches!(typed.handle(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), modal::ModalOutcome::Continue));
    }
    assert!(matches!(typed.handle(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), modal::ModalOutcome::Continue));
    for c in "all".chars() {
        assert!(matches!(typed.handle(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), modal::ModalOutcome::Continue));
    }
    assert!(matches!(typed.handle(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), modal::ModalOutcome::Confirm(_)));
}
