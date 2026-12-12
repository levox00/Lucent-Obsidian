use super::*;

const GROUP: &str = "lucent:group:1";

#[test]
fn pull_a_whole_group_from_any_edge_without_moving_or_duplicating_its_pin() {
    for edge in ["top", "bottom", "left", "right"] {
        let mut d = grouped_dock(edge, 5);
        let icon = midpoint(d.icon_rect(GROUP).unwrap());
        let away = |offset: f32| match edge {
            "left" => (icon.0 + offset, icon.1),
            "right" => (icon.0 - offset, icon.1),
            "top" => (icon.0, icon.1 + offset),
            _ => (icon.0, icon.1 - offset),
        };
        let dest = away(140.0);
        d.pointer_down(Button::Left, icon, None);
        d.pointer_move(away(12.0));
        assert_eq!(d.tear_off(), None);
        let halfway = away((if d.side() { d.screen_pill()[2] } else { d.screen_pill()[3] }) * 0.5 + PULL_OUT * 0.5);
        d.pointer_move(halfway);
        assert!(d.can_cancel_app_gesture() && d.tear_off().is_none());
        let preview = d.frame(1.0, &mut Fixed, 1.0);
        assert!(preview.quads[preview.over.0..].iter().any(|q| inside(q.rect, halfway)));
        d.pointer_move(dest);
        assert_eq!(d.tear_off(), Some(Command::FloatGroup(GROUP.into(), dest)), "{edge}");
        assert!(!d.holds_pointer() && !d.widgets.input.down);
        assert_eq!(d.tear_off(), None);
        assert_eq!(d.pointer_up(Button::Left, dest, &mut Fixed, 1.0), None);
        assert_eq!(d.apps[1].id, GROUP);
        assert_eq!(d.apps[1].children.len(), 5);
        assert!(d.pin_marker().is_none() && !d.groups.busy());

        // A release can be delivered before the last pointer move.
        d.pointer_down(Button::Left, icon, None);
        assert_eq!(d.pointer_up(Button::Left, dest, &mut Fixed, 1.0), Some(Command::FloatGroup(GROUP.into(), dest)));
        assert!(!d.holds_pointer() && !d.widgets.input.down);
    }
}

#[test]
fn moving_along_the_bar_reorders_and_single_apps_cannot_float() {
    let mut d = grouped_dock("bottom", 2);
    let icon = centre(&d, GROUP);
    let app = centre(&d, "a");
    let first = (app.0 - 4.0, app.1);
    d.pointer_down(Button::Left, icon, None);
    d.pointer_move(first);
    assert_eq!(d.tear_off(), None);
    assert_eq!(d.pointer_up(Button::Left, first, &mut Fixed, 1.0),
        Some(Command::SaveOrder(vec![GROUP.into(), "a".into(), "c".into()])));

    let mut d = grouped_dock("bottom", 2);
    d.pointer_down(Button::Left, app, None);
    d.pointer_move((app.0, app.1 - 135.0));
    assert_eq!(d.tear_off(), None);
    d.dismiss();
    d.pointer_down(Button::Left, icon, None);
    d.pointer_move(first);
    d.dismiss();
    d.pointer_move((icon.0, icon.1 - 135.0));
    assert_eq!(d.tear_off(), None);
    assert!(!d.holds_pointer());
}

#[test]
fn pull_a_directory_to_the_desktop_from_any_edge_and_keep_its_pin() {
    let path = r"C:\Photos";
    for (edge, dx, dy) in [("bottom", 0.0, -150.0), ("top", 0.0, 150.0), ("left", 150.0, 0.0), ("right", -150.0, 0.0)] {
        let mut d = grouped_dock(edge, 2);
        let mut folder = app(path, &[]);
        folder.pinned_path = Some(path.into());
        folder.launch_path = Some(path.into());
        folder.is_folder = true;
        d.set_apps(vec![folder]);
        d.frame(1.0, &mut Fixed, 1.0);
        let p = midpoint(d.icon_rect(path).unwrap());
        let dest = (p.0 + dx, p.1 + dy);
        d.pointer_down(Button::Left, p, None);
        d.pointer_move(dest);
        assert_eq!(d.tear_off(), Some(Command::FloatGroup(path.into(), dest)), "{edge}");
        assert_eq!(d.pointer_up(Button::Left, dest, &mut Fixed, 1.0), None);
        assert!(!d.holds_pointer() && !d.folders.busy());
        assert_eq!(d.apps[0].folder_path(), Some(path));
        d.pointer_down(Button::Left, p, None);
        assert_eq!(d.pointer_up(Button::Left, dest, &mut Fixed, 1.0), Some(Command::FloatGroup(path.into(), dest)));
    }
}

#[test]
fn context_menus_offer_a_folder_picker_explorer_and_a_floating_group() {
    let mut d = grouped_dock("bottom", 2);
    let choose = |d: &mut Dock, action: Action| {
        let menu = d.menu.as_ref().unwrap();
        let at = midpoint(menu.rows[menu.entries.iter().position(|e| e.action == action).unwrap()]);
        click(d, Button::Left, at)
    };
    d.open_menu(None, (500.0, 210.0), &mut Fixed, 1.0);
    assert_eq!(choose(&mut d, Action::PickFolder), Some(Command::PickFolder));
    let icon = centre(&d, GROUP);
    click(&mut d, Button::Right, icon);
    assert!(matches!(choose(&mut d, Action::FloatGroup), Some(Command::FloatGroup(id, (_, y))) if id == GROUP && y < icon.1));

    let path = r"C:\Projects";
    let mut folder = app(path, &[]);
    folder.pinned_path = Some(path.into());
    folder.launch_path = Some(path.into());
    folder.is_folder = true;
    d.set_apps(vec![folder]);
    d.frame(1.0, &mut Fixed, 1.0);
    let icon = centre(&d, path);
    click(&mut d, Button::Right, icon);
    let entries = &d.menu.as_ref().unwrap().entries;
    assert_eq!(entries[0].label, "Im Explorer öffnen");
    assert!(entries.iter().all(|e| e.action != Action::Uninstall));
    assert_eq!(choose(&mut d, Action::Open), Some(Command::LaunchDirect(path.into())));
}

#[test]
fn folder_inside_a_group_takes_over_its_glass_and_closes_with_the_pin() {
    let mut d = grouped_dock("bottom", 2);
    let folder = &mut d.apps[1].children[0];
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/dock/tests");
    folder.pinned_path = Some(path.to_string_lossy().into_owned());
    folder.launch_path = folder.pinned_path.clone();
    folder.is_folder = true;
    let icon = centre(&d, GROUP);
    click(&mut d, Button::Left, icon);
    let frame = d.frame(1.0, &mut Fixed, 1.0);
    let tile = frame.quads.iter().find(|q| q.tex[0] == 1.0 && q.rect[2] == d.size.icon).unwrap();
    assert_eq!(click(&mut d, Button::Left, midpoint(tile.rect)), None);
    let frame = d.frame(1.0, &mut Fixed, 1.0);
    assert!(!d.groups.busy() && d.folders.busy());
    assert_eq!(frame.group, d.folders.panel);
    assert!(frame.group.is_some() && d.holds());
    // Both the animation and the subsequent idle timer drive the directory reader.
    let mut frame = frame;
    for _ in 0..60 {
        if !frame.moving { break }
        frame = d.frame(1.0 / 30.0, &mut Fixed, 1.0);
    }
    assert!(frame.wake.is_some());
    d.set_apps(vec![app("a", &[])]);
    d.frame(1.0, &mut Fixed, 1.0);
    assert!(!d.folders.busy() && d.group_capture().is_none());
}
