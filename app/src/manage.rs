use std::sync::mpsc::channel;

use egui::{Rect, Ui, pos2, vec2};
use zeroize::Zeroizing;

use crate::app::{Action, Ctx};
use crate::icons;
use crate::home::word_grid;
use crate::picker;
use crate::session::{Cmd, Conn, Status};
use crate::theme::{BODY, Face, SMALL, Theme, pick};
use crate::wallet::{Job, WalletPage};
use crate::widgets::{self, Button, Field, Kind, Tone};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    Seed,
    Keys,
}

pub enum Modal {
    Reveal { what: Secret, password: String, shown: Option<Vec<(String, Zeroizing<String>)>>, error: Option<String> },
    Rename { name: String },
    Icon,
    Password { old: String, new: String, confirm: String, error: Option<String>, done: bool },
    Rescan { height: String, error: Option<String> },
    Remove { password: String, sure: bool, last: bool, error: Option<String> },
    NewAccount { label: String },
}

impl Modal {
    pub fn reveal(what: Secret) -> Modal {
        Modal::Reveal { what, password: String::new(), shown: None, error: None }
    }
}

impl WalletPage {
    pub fn manage(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect, status: &Status) -> Option<Action> {
        self.give_back_focus(ui);
        let th = cx.th;
        let mut chosen = None;
        let mut action = None;
        widgets::pane(ui, rect, "manage", vec2(32.0, 18.0), |ui| {
            widgets::narrow(ui, 720.0, |ui| {
                widgets::title(ui, &th, "Wallet");
                ui.add_space(14.0);
                chosen = self.manage_rows(ui, cx);
                let state = match &status.conn {
                    Conn::Online => "connected",
                    Conn::Connecting => "connecting",
                    Conn::Offline(_) => "offline",
                };
                if setting_row(ui, &th, "Node", &format!("{}, {state}", widgets::node_host(&status.node)), "Settings", "") {
                    action = Some(Action::Settings(1));
                }

                widgets::rule(ui, &th);
                ui.add_space(34.0);
                widgets::line(ui, 24.0, "Remove this wallet", (BODY, Face::Medium, th.text));
                widgets::narrow(ui, 520.0, |ui| {
                    widgets::para(ui, "Deletes the encrypted file from this computer. You can only get the wallet back with its recovery phrase or keys.", SMALL, th.soft);
                });
                ui.add_space(14.0);
                if Button::new("Remove wallet\u{2026}", Kind::Danger).show(ui, &th, 36.0).clicked() {
                    chosen = Some(Modal::Remove { password: String::new(), sure: false, last: false, error: None });
                }
            });
        });
        if chosen.is_some() {
            self.modal = chosen;
            self.opener = ui.memory(|m| m.focused()).map(|id| (id, 0));
        }

        action
    }

    fn manage_rows(&self, ui: &mut Ui, cx: &Ctx) -> Option<Modal> {
        let th = cx.th;
        let mut chosen = None;
        if setting_row(ui, &th, "Name", &self.name, "Rename", "") {
            chosen = Some(Modal::Rename { name: self.name.clone() });
        }

        let look = cx.look(&self.path);
        if setting_row(ui, &th, "Icon", "Shown in the list and on the tab", "Choose", &look.icon) {
            chosen = Some(Modal::Icon);
        }

        let phrase = pick(self.cache.polyseed, "16-word Polyseed", "25-word phrase");
        if self.cache.has_seed && setting_row(ui, &th, "Recovery phrase", phrase, "Show", "") {
            chosen = Some(Modal::reveal(Secret::Seed));
        }

        if setting_row(ui, &th, "Keys", pick(self.view_only, "View key and public keys", "View key, spend key, public keys"), "Show", "") {
            chosen = Some(Modal::reveal(Secret::Keys));
        }

        let height = self.cache.restore_height;
        if setting_row(ui, &th, "Restore height", &format!("Scanning from block {}", hollow_core::amount::group(height)), "Rescan", "") {
            chosen = Some(Modal::Rescan { height: height.to_string(), error: None });
        }

        if setting_row(ui, &th, "Password", "Encrypts this wallet's file", "Change", "") {
            chosen = Some(Modal::Password { old: String::new(), new: String::new(), confirm: String::new(), error: None, done: false });
        }

        chosen
    }

    pub fn revealed(&mut self, res: Result<Vec<(String, Zeroizing<String>)>, String>) {
        if let Some(Modal::Reveal { shown, error, password, .. }) = &mut self.modal {
            password.clear();
            match res {
                Ok(list) => *shown = Some(list),
                Err(err) => *error = Some(err),
            }
        }
    }

    pub fn password_done(&mut self, res: Result<(), String>) {
        if let Some(Modal::Password { error, done, old, new, confirm }) = &mut self.modal {
            old.clear();
            new.clear();
            confirm.clear();
            match res {
                Ok(()) => *done = true,
                Err(err) => *error = Some(err),
            }
        }
    }

    fn spawn<F>(&mut self, cx: &Ctx, work: F)
    where
        F: FnOnce(&hollow_core::sync::Shared) -> Job + Send + 'static,
    {
        let shared = match &self.session {
            Some(s) => s.wallet.clone(),
            None => return,
        };
        let (tx, rx) = channel();
        cx.rt.spawn_blocking(move || {
            let _ = tx.send(work(&shared));
        });
        self.job = Some(rx);
    }

    pub fn modal_ui(&mut self, ui: &mut Ui, cx: &mut Ctx, status: &Status) {
        let th = cx.th;
        let Some(mut modal) = self.modal.take() else { return };
        if matches!(modal, Modal::Icon) {
            self.modal = picker::dialog(ui, cx, &self.path, &self.name).then_some(modal);
            return;
        }

        let width = pick(matches!(modal, Modal::Reveal { .. }), 600.0, 420.0);
        let mut keep = true;
        let salt = ("wallet", self.path.clone());
        let closed = widgets::modal(ui, &th, salt, width, |ui| keep = self.modal_body(ui, cx, &mut modal));
        let busy = self.job.is_some() || status.busy;
        if closed && !busy {
            keep = false;
        }

        if keep && self.modal.is_none() {
            self.modal = Some(modal);
        }
    }

    fn give_back_focus(&mut self, ui: &Ui) {
        if self.modal.is_some() {
            return;
        }

        let Some((id, tries)) = self.opener else { return };
        if tries > 3 || ui.memory(|m| m.has_focus(id)) {
            self.opener = None;
            return;
        }

        self.opener = Some((id, tries + 1));
        ui.memory_mut(|m| m.request_focus(id));
        ui.ctx().request_repaint();
    }

    fn modal_body(&mut self, ui: &mut Ui, cx: &Ctx, modal: &mut Modal) -> bool {
        match modal {
            Modal::Reveal { what, password, shown, error } => self.reveal_ui(ui, cx, what, password, shown, error),
            Modal::Rename { name } => self.rename_ui(ui, cx, name),
            Modal::Password { old, new, confirm, error, done } => self.password_ui(ui, cx, [old, new, confirm], error, done),
            Modal::Rescan { height, error } => self.rescan_ui(ui, cx, height, error),
            Modal::Remove { password, last: true, .. } => self.last_check(ui, cx, password),
            Modal::Remove { password, sure, error, .. } => self.remove_ui(ui, cx, password, sure, error),
            Modal::NewAccount { label } => self.account_ui(ui, cx, label),
            Modal::Icon => true,
        }
    }

    fn reveal_ui(
        &mut self,
        ui: &mut Ui,
        cx: &Ctx,
        what: &Secret,
        password: &mut String,
        shown: &mut Option<Vec<(String, Zeroizing<String>)>>,
        error: &mut Option<String>,
    ) -> bool {
        let th = cx.th;
        let title = match what {
            Secret::Seed => "Recovery phrase",
            Secret::Keys => "Wallet keys",
        };
        widgets::title(ui, &th, title);
        ui.add_space(8.0);
        if let Some(list) = shown {
            show_secrets(ui, cx, list, matches!(what, Secret::Seed));
            ui.add_space(14.0);
            return !Button::new("Hide", Kind::Main).show(ui, &th, 38.0).clicked();
        }

        widgets::para(ui, "Anyone who sees these can take your money. Make sure nobody is looking at your screen.", BODY, th.soft);
        ui.add_space(18.0);
        let resp = Field::new(password).hint("Wallet password").password().error(error.is_some()).fill(ui, &th, 40.0);
        widgets::focus_if_idle(ui, &resp);
        problem(ui, &th, error);

        let enter = widgets::entered(ui, &resp);
        ui.add_space(18.0);
        let (go, keep) = confirm_row(ui, &th, "Show", Kind::Main, !password.is_empty(), self.job.is_some());
        if (go || enter) && !password.is_empty() && self.job.is_none() {
            *error = None;
            let pw = Zeroizing::new(password.clone());
            let seed = matches!(what, Secret::Seed);
            self.spawn(cx, move |shared| Job::Revealed(read_secrets(shared, &pw, seed)));
        }

        keep
    }

    fn rename_ui(&mut self, ui: &mut Ui, cx: &Ctx, name: &mut String) -> bool {
        let th = cx.th;
        widgets::title(ui, &th, "Rename wallet");
        ui.add_space(8.0);
        let resp = Field::new(name).hint("Wallet name").fill(ui, &th, 40.0);
        widgets::focus_if_idle(ui, &resp);
        let enter = widgets::entered(ui, &resp) && !name.trim().is_empty();
        ui.add_space(18.0);
        let (go, keep) = confirm_row(ui, &th, "Save", Kind::Main, !name.trim().is_empty(), false);
        if !go && !enter {
            return keep;
        }

        if let Some(session) = &self.session {
            let mut guard = session.wallet.lock().expect("wallet lock");
            if guard.rename(name).is_ok() {
                self.name = name.trim().to_string();
            }
        }

        false
    }

    fn password_ui(&mut self, ui: &mut Ui, cx: &Ctx, fields: [&mut String; 3], error: &mut Option<String>, done: &mut bool) -> bool {
        let th = cx.th;
        let [old, new, confirm] = fields;
        widgets::title(ui, &th, "Change password");
        ui.add_space(8.0);
        if *done {
            widgets::notice(ui, &th, Tone::Good, "Password changed. The wallet file was re-encrypted.");
            ui.add_space(18.0);
            return !Button::new("Done", Kind::Main).show(ui, &th, 38.0).clicked();
        }

        widgets::label(ui, &th, "Current password");
        let resp = Field::new(old).password().fill(ui, &th, 40.0);
        widgets::focus_if_idle(ui, &resp);
        ui.add_space(16.0);
        widgets::label(ui, &th, "New password");
        Field::new(new).hint("At least 8 characters").password().fill(ui, &th, 40.0);
        ui.add_space(8.0);
        let mismatch = !confirm.is_empty() && confirm != new;
        Field::new(confirm).hint("Type it again").password().error(mismatch).fill(ui, &th, 40.0);
        problem(ui, &th, error);

        ui.add_space(18.0);
        let valid = !old.is_empty() && new.chars().count() >= 8 && new == confirm;
        let (go, keep) = confirm_row(ui, &th, "Change password", Kind::Main, valid, self.job.is_some());
        if go && valid && self.job.is_none() {
            *error = None;
            let (o, n) = (Zeroizing::new(old.clone()), Zeroizing::new(new.clone()));
            self.spawn(cx, move |shared| Job::Password(shared.lock().expect("wallet lock").change_password(&o, &n).map_err(|e| e.to_string())));
        }

        keep
    }

    fn rescan_ui(&mut self, ui: &mut Ui, cx: &Ctx, height: &mut String, error: &mut Option<String>) -> bool {
        let th = cx.th;
        widgets::title(ui, &th, "Rescan");
        ui.add_space(8.0);
        widgets::para(ui, "Hollow forgets what it found and scans the chain again from this block. Use it if a payment seems to be missing. It also forgets who past payments went to and their transaction keys.", BODY, th.soft);
        ui.add_space(10.0);
        widgets::label(ui, &th, "Start at block");
        Field::new(height).hint("Block height").fill(ui, &th, 40.0);
        problem(ui, &th, error);

        ui.add_space(18.0);
        let (go, keep) = confirm_row(ui, &th, "Rescan", Kind::Main, !height.trim().is_empty(), false);
        if !go {
            return keep;
        }

        let Some(session) = &self.session else { return false };
        match rescan_from(height, session.status().progress.tip) {
            Ok(h) => {
                session.send(Cmd::Rescan(h));
                self.cache.loaded = false;
                false
            }
            Err(err) => {
                *error = Some(err);
                true
            }
        }
    }

    fn remove_ui(&mut self, ui: &mut Ui, cx: &Ctx, password: &mut String, sure: &mut bool, error: &mut Option<String>) -> bool {
        let th = cx.th;
        widgets::title(ui, &th, &format!("Remove {}", self.name));
        ui.add_space(8.0);
        widgets::notice(ui, &th, Tone::Warn, "This deletes the wallet file. Without the recovery phrase or keys, the money in it is gone for good.");
        ui.add_space(14.0);
        widgets::check(ui, &th, sure, pick(self.cache.has_seed, "I have this wallet's recovery phrase", "I have this wallet's private keys"));
        ui.add_space(12.0);
        widgets::label(ui, &th, "Wallet password");
        let resp = Field::new(password).password().error(error.is_some()).fill(ui, &th, 40.0);
        widgets::focus_if_idle(ui, &resp);
        problem(ui, &th, error);

        ui.add_space(18.0);
        let (go, keep) = confirm_row(ui, &th, "Continue", Kind::Plain, *sure && !password.is_empty(), self.job.is_some());
        if go {
            *error = None;
            let pw = Zeroizing::new(password.clone());
            self.spawn(cx, move |shared| {
                let good = shared.lock().expect("wallet lock").check_password(&pw);

                Job::Cleared(pick(good, Ok(()), Err("Wrong password.".into())))
            });
        }

        keep
    }

    fn last_check(&mut self, ui: &mut Ui, cx: &Ctx, password: &str) -> bool {
        let th = cx.th;
        let file = self.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        widgets::title(ui, &th, "Delete this wallet permanently?");
        ui.add_space(8.0);
        widgets::fact(ui, &th, "Wallet", &self.name, Face::Medium);
        widgets::path_fact(ui, &th, "File", &file);
        let folder = self.path.parent().map(|d| d.display().to_string()).unwrap_or_default();
        widgets::path_fact(ui, &th, "Folder", &folder);
        ui.add_space(8.0);
        widgets::para(ui, "Only this file is erased, right away. There is no undo and nothing goes to the trash. Your other wallets aren't touched.", BODY, th.soft);
        ui.add_space(20.0);
        let rect = widgets::row(ui, 38.0);
        if self.job.is_some() {
            widgets::spinner(ui, &th, pos2(rect.left() + 10.0, rect.center().y), 7.0);
            return true;
        }

        let half = (rect.width() - 10.0) / 2.0;
        let spot = |x: f32| Rect::from_min_size(pos2(x, rect.top()), vec2(half, 38.0));
        let stay = Button::new("Keep wallet", Kind::Plain).at(ui, &th, spot(rect.left()));
        widgets::focus_if_idle(ui, &stay);
        if Button::new("Delete permanently", Kind::Danger).at(ui, &th, spot(rect.right() - half)).clicked() {
            self.erase(password);
        }

        !stay.clicked()
    }

    pub fn cleared(&mut self, res: Result<(), String>) {
        let Some(Modal::Remove { last, error, .. }) = &mut self.modal else { return };
        *last = res.is_ok();
        *error = res.err();
    }

    fn erase(&mut self, password: &str) {
        let Some(session) = &self.session else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        session.send(Cmd::Erase(Zeroizing::new(password.to_string()), tx));
        self.job = Some(rx);
    }

    fn account_ui(&mut self, ui: &mut Ui, cx: &Ctx, label: &mut String) -> bool {
        let th = cx.th;
        widgets::title(ui, &th, "New account");
        ui.add_space(8.0);
        widgets::para(ui, "Accounts keep balances apart inside one wallet, like separate pockets. Same recovery phrase.", BODY, th.soft);
        ui.add_space(14.0);
        let resp = Field::new(label).hint("Business").fill(ui, &th, 40.0);
        widgets::focus_if_idle(ui, &resp);
        let enter = widgets::entered(ui, &resp) && !label.trim().is_empty();
        ui.add_space(18.0);
        let (go, keep) = confirm_row(ui, &th, "Create account", Kind::Main, !label.trim().is_empty(), false);
        if go || enter {
            self.choose_account(label);
        }

        keep && !go && !enter
    }
}

// The tip is 0 until the first sync has reached a node.
fn rescan_from(text: &str, tip: u64) -> Result<u64, String> {
    let height = text.trim().replace(',', "").parse::<u64>().map_err(|_| "Enter a block number.")?;
    if tip > 0 && height > tip {
        return Err(format!("The chain is only at block {}. Enter an earlier one.", hollow_core::amount::group(tip)));
    }

    Ok(height)
}

fn read_secrets(shared: &hollow_core::sync::Shared, password: &str, seed: bool) -> Result<Vec<(String, Zeroizing<String>)>, String> {
    let guard = shared.lock().expect("wallet lock");
    if !guard.check_password(password) {
        return Err("Wrong password.".into());
    }

    if seed {
        let words = guard.seed(password).ok_or("This wallet has no recovery phrase.")?;
        return Ok(vec![("Recovery phrase".into(), words)]);
    }

    let keys = &guard.keys;
    let mut out = vec![("Primary address".to_string(), Zeroizing::new(keys.address(0, 0).to_string()))];
    out.push(("Private view key".into(), keys.view_hex()));
    if let Some(spend) = keys.spend_hex() {
        out.push(("Private spend key".into(), spend));
    }

    out.push(("Public view key".into(), Zeroizing::new(keys.view_pub_hex())));
    out.push(("Public spend key".into(), Zeroizing::new(keys.spend_pub_hex())));

    Ok(out)
}

fn show_secrets(ui: &mut Ui, cx: &Ctx, list: &[(String, Zeroizing<String>)], seed: bool) {
    if seed {
        word_grid(ui, cx, &list[0].1);
        return;
    }

    for (title, value) in list {
        widgets::copy_block(ui, &cx.th, title, value);
    }
}

fn problem(ui: &mut Ui, th: &Theme, error: &Option<String>) {
    let Some(err) = error else { return };
    ui.add_space(8.0);
    widgets::note(ui, "triangle-alert", th.bad, err, th.bad);
}

fn confirm_row(ui: &mut Ui, th: &Theme, label: &str, kind: Kind, enabled: bool, busy: bool) -> (bool, bool) {
    let rect = widgets::row(ui, 38.0);
    if busy {
        widgets::spinner(ui, th, pos2(rect.left() + 10.0, rect.center().y), 7.0);
        return (false, true);
    }

    let main = Button::new(label, kind).enabled(enabled);
    let spot = Rect::from_min_size(rect.min, vec2(main.wide(ui), 38.0));
    let go = main.at(ui, th, spot).clicked();
    let next = Rect::from_min_size(pos2(spot.right() + 8.0, rect.top()), vec2(84.0, 38.0));
    let cancel = Button::new("Cancel", Kind::Bare).at(ui, th, next).clicked();

    (go && enabled, !cancel)
}

fn setting_row(ui: &mut Ui, th: &Theme, title: &str, value: &str, button: &str, icon: &str) -> bool {
    widgets::rule(ui, th);
    let rect = widgets::row(ui, 53.0);
    let y = rect.center().y;
    let mut x = rect.left() + pick(rect.width() < 520.0, 130.0, 200.0);
    widgets::left(ui, rect.left(), y, title, (BODY, Face::Regular, th.soft));
    if !icon.is_empty() {
        icons::draw(ui.painter(), pos2(x + 9.0, y), 18.0, icon, th.text);
        x += 30.0;
    }

    widgets::fit(ui, pos2(x, y), egui::Align2::LEFT_CENTER, value, (BODY, Face::Regular, th.text), rect.right() - 100.0 - x);
    let spot = Rect::from_min_size(pos2(rect.right() - 88.0, y - 16.0), vec2(88.0, 32.0));

    ui.push_id(title, |ui| Button::new(button, Kind::Plain).at(ui, th, spot).clicked()).inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescan_stays_on_the_chain() {
        assert_eq!(rescan_from(" 3,700,000 ", 3_800_000), Ok(3_700_000));
        assert_eq!(rescan_from("3800000", 3_800_000), Ok(3_800_000));
        assert_eq!(rescan_from("38000000", 3_800_000), Err("The chain is only at block 3,800,000. Enter an earlier one.".into()));
        assert_eq!(rescan_from("38000000", 0), Ok(38_000_000));
        assert!(rescan_from("soon", 3_800_000).is_err());
    }
}
