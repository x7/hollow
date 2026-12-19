# UI review, 18 December 2026

Checked all 34 screenshots in dark and light mode at 1280×800 and 760×540. Fixed items are marked.

## Fix first: trust and safety

- [x] The review screen made the first two and last two groups of the address bright, which encouraged checking only the ends. All groups now look the same, and the warning asks you to check every group.
- [x] At small window sizes the "you can't undo this" warning sat below the fold on the review screen. It now stays in the fixed footer, and the address uses a smaller size so all of it fits.
- [x] Send All with hidden balances showed only dots. It now says "You are sending everything in Main", explains that the fee comes out of the amount, and labels the amount row "Amount, everything".
- [x] "From" only named the account. It now shows wallet and account ("Everyday · Main").
- [x] While syncing, the balance looked current. It now turns grey, with a spinner and "Catching up, 61%. Amounts may still change." Offline and connecting states get their own wording, so the state doesn't rely on colour.
- [x] The disabled Send button gave no reason. A line under the password field now explains it.
- [x] Removing a wallet now lists the folder too, and says other wallets aren't touched.

## Fix next: clarity

- [x] The Connection panel listed node, block, latency and route. It's now one status line plus host and route. The details are still in the sidebar footer and in Settings.
- [x] In small windows, unlocking payments pushed the transaction list off screen. They're now one compact row each.
- [x] Receive: the selected address only had a faint background. It now has an orange bar and a bold label. Address status shows as a tag with an icon, newly made addresses are tagged "New" and announced, and unused addresses say "Nothing yet" instead of 0.0000.
- [x] The selected option in segmented controls was hard to tell apart. It now has a lighter fill and a border.
- [x] The empty start screen offered Create and Restore twice. The sidebar now just says there are no wallets.

## Small touches

- [x] Buttons show a pressed state.
- [x] Copy buttons turn into a green tick for 1.6 seconds, with "Copied" as the tooltip.

## Left as they are, on purpose

- The overview header and button layout: they work at every size tested.
- The wizard step list already marks finished steps with a tick.
- The light theme only needed the segmented control change. Contrast is checked by `text_stays_readable_on_every_surface`.

## Still open

- Long folder paths in the removal dialog are cut at the end, not the middle.
- Hover states can only be checked by hand. The screenshots show them only where the pointer happened to be.
- Screen reader support is still missing (accesskit is off).

# Correctness and edge-case audit, 18 December 2026

Severity: high means someone could misunderstand money or lose track of a secret, medium means a real usability gap, low means polish.

## Fixed

- **High.** Send All promised the account would be "empty afterwards". Send All only spends unlocked funds (`core/src/send.rs`, `candidates` uses `spendable`), so locked money stays. The review now says "everything available", names the locked amount that stays (masked when hidden), and lists "Recipient gets", "Network fee" and "Taken from {account}" as separate rows.
- **High.** With balances hidden, the network fee of a Send All showed in full. It's masked like the amount now. The hidden test also treats past fees as secret.
- **Medium.** Closing a wallet dialog with Escape lost keyboard focus. Focus now returns to the button that opened it, covered by `dialogs_work_from_the_keyboard`.
- **Medium.** Payment failures didn't always say whether money left. A wrong password, a node rejection, a signing failure and being offline now say "Nothing was sent", and the offline text says what to do.
- **Medium.** No screen reader support. AccessKit is on. Every custom control has a role and a name, and selected states are reported. Labels follow hidden mode, and phrases and keys are never spoken (`screen_readers_hear_names_but_no_secrets`).
- **Medium.** Keyboard zoom (Ctrl+Plus) could shrink the minimum window below the tested layout and clip it. Zoom is now capped at what the window can hold.
- **Low.** Long paths were cut at the end. They are now shortened in the middle, keeping the file name and the top folder, with the full path in a tooltip. This applies to the removal dialog, the start screen and Settings.
- **Low.** The small-window review footer cut off the source wallet. It now reads "from Everyday · Main, fee …".

## Checked, no change needed

- Double clicks: Review switches to a building state and Send clears the password, so neither can fire twice.
- Resizing mid-review keeps the step, the typed password and the warning (`resizing_during_review_keeps_the_payment`).
- Very long names in German, Russian and Japanese, balances near the u64 limit and 3,000 history rows fit at every tested size with nothing off screen (`extreme_inputs_stay_readable`, scene 35).
- Enter in the review password field doesn't send, on purpose. Sending takes Tab to the button and then Enter or Space.

## Still open

- Recovery phrases aren't read aloud, so a blind user can't hear their phrase. That's a policy decision, not a bug.
- I couldn't press Ctrl+Plus in a live window (Xvfb has no window manager). The zoom cap is unit-tested only.
- Orca, Narrator and VoiceOver haven't been tried. The tests read the AccessKit tree directly.
- Focus goes back after wallet dialogs only. Settings and the history detail rely on egui's defaults.
