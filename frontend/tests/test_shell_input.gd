extends SceneTree

# Pass the synthetic fixture directory and a temporary profile directory after --.
const Main: PackedScene = preload("res://titles/kaitou/main.tscn")
const Shell = preload("res://common/AoiViewportShell.gd")
var failed: bool = false

func _initialize() -> void:
	_run.call_deferred()
	if create_timer(15).timeout.connect(func() -> void: quit(2)) != OK:
		quit(2)

func _check(ok: Variant, message: String) -> void:
	if ok != true:
		failed = true
		push_error(message)

func _click(button: MouseButton, at: Vector2 = Vector2(20, 20)) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	root.push_input(motion, true)
	for down: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = button
		event.position = at
		event.pressed = down
		root.push_input(event, true)

func _key(code: Key, down: bool = true) -> void:
	var event: InputEventKey = InputEventKey.new()
	event.keycode = code
	event.pressed = down
	root.push_input(event, true)

func _run() -> void:
	if OS.get_cmdline_user_args().size() < 2:
		push_error("Expected synthetic fixture and temporary profile directories")
		quit(1)
		return
	var shell: Shell = Main.instantiate() as Shell
	_check(shell.mouse_filter == Control.MOUSE_FILTER_IGNORE, "Scene blocks clicks")
	shell.title_id = "synthetic"
	shell.confirm_actions = ["open"]
	shell.cancel_actions = ["cancel", "reorder"]
	root.add_child(shell)
	var loader: BlueprintLoader = shell.loader
	if loader == null:
		shell.free()
		quit(1)
		return
	while loader.pending > 0:
		await process_frame
	await process_frame
	_check(loader.mouse_filter == Control.MOUSE_FILTER_IGNORE, "Loader blocks clicks")
	var target: Dictionary = {"cursor_target": "play"}
	_check(shell._entry_button(target) == null, "Mid-screen toggle moved cursor")
	target["cursor_page"] = 1
	_check(shell._entry_button(target) != null, "Missing entry button")
	_check(shell._entry_button(target) == null, "Repeated cursor warp")
	_check(shell._entry_button({"cursor_target": "missing"}) == null, "Unknown cursor target")
	var system_lang: String = OS.get_locale().left(2).to_lower()
	_check(shell.active_ui_lang == (system_lang if system_lang in ["zh", "ja"] else "en"), "CLI system locale")
	_key(KEY_F1)
	var ui: Shell.Settings = shell.settings
	ui.language.item_selected.emit(2)
	_check(not ui.import_button.visible, "Unsupported title offers import")
	ui._info["save_import_available"] = true
	ui._confirming(false)
	_check(ui.import_button.visible, "Missing import action")
	ui.import_button.pressed.emit()
	_check(ui.confirmation.visible and not ui.overwrite.button_pressed, "Unsafe import default")
	ui.overwrite.button_pressed = true
	ui.cancel_import.pressed.emit()
	_check(not ui.confirmation.visible and not ui.overwrite.button_pressed, "Import cancellation")
	ui._summary({"slots_skipped": [{"slot": 1, "reason": "existing_slot"}, {"slot": 3, "reason": "invalid_slot_data"}, {"slot": 4, "reason": "future_reason"}], "slots_imported": [2], "read_imported": 23, "unlocks_imported": 4})
	_check("23" in ui.status.text and ui.status.tooltip_text == "1 · Slot already occupied\n3 · Invalid save data\n4 · future_reason", "Import summary")
	ui.open()
	_check(ui.status.text.is_empty() and ui.status.tooltip_text.is_empty() and ui._status_key.is_empty(), "Stale import feedback")
	_check(ui.heading.text == "Modern Aoi Settings" and not FileAccess.file_exists(OS.get_cmdline_user_args()[0].path_join("modern-aoi.toml")), "session-only language")
	_key(KEY_ESCAPE)
	_check(not shell.debug_overlay.visible, "Overlay starts visible")
	_key(KEY_F3)
	_check(shell.debug_overlay.visible, "F3 did not show overlay")
	_key(KEY_F3)
	_check(not shell.debug_overlay.visible, "F3 did not hide overlay")
	_click(MOUSE_BUTTON_RIGHT)
	_check(loader.last_event.get("target") == "reorder", "Canvas cancel missed")
	_click(MOUSE_BUTTON_LEFT)
	_check(loader.view["modal"] == "editor", "Canvas confirm missed")
	var revision: Variant = loader.view["screen_rev"]
	_click(MOUSE_BUTTON_LEFT)
	_check(loader.view["screen_rev"] == revision, "Modal leaked a click")
	_click(MOUSE_BUTTON_RIGHT)
	_check(loader.view["modal"] == null and loader.last_event.get("target") == "cancel", "Modal cancel missed")

	loader.view["values"]["key_bindings"] = [null, null, null, "KeyX"]
	_key(KEY_X)
	_key(KEY_X, false)
	_check(loader.last_event.get("target") == "nav:right", "Rebound navigation missed")
	loader.send("reorder")

	var box: AoiTextBox = AoiTextBox.new()
	box.name = "dialogue"
	loader.blueprint["roles"] = {"dialogue_box": box.name}
	box.text = "ABCDE"
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	loader.add_child(box)
	box.start_reveal(2.0)
	_check(box.is_revealing() and box.visible_characters == 1, "Reveal start")
	box.step_reveal(0.5)
	_check(box.visible_characters == 2, "Reveal cadence")
	box.step_reveal(1.5)
	_check(not box.is_revealing() and box.visible_characters == -1, "Reveal finish")
	box.start_reveal(0.0)
	_check(not box.is_revealing() and box.visible_characters == -1, "Instant reveal")
	var values: Dictionary = loader.view["values"]
	values["text_speed_cps"] = 2.0
	values["line_id"] = "sample"
	values["key_bindings"] = [null, null, null, null, null, null, null, null, "KeyZ"]
	loader.render(loader.view)
	_check(box.is_revealing(), "Line did not start reveal")
	_click(MOUSE_BUTTON_LEFT)
	_check(not box.is_revealing() and box.visible_characters == -1 and loader.view["modal"] == null, "Reveal-first click")
	box.start_reveal(2.0)
	_key(KEY_SPACE)
	_check(not box.is_revealing() and loader.view["modal"] == null, "Reveal-first key")
	for code: Key in [KEY_Z, KEY_CTRL]:
		_key(code)
		_check(shell.skip_held, "Skip press")
		_key(code, false)
		_check(not shell.skip_held, "Skip release")
	_click(MOUSE_BUTTON_LEFT, Vector2(140, 630))
	_check(loader.last_event.get("target") == "play" and loader.audio.is_channel_playing("voice"), "Button click")
	values = loader.view["values"]
	values["inactive_audio_db"] = -80.0
	values["auto_voice_wait"] = true
	values["auto_mode"] = true
	shell.notification(MainLoop.NOTIFICATION_APPLICATION_FOCUS_OUT)
	var player: AudioStreamPlayer = loader.audio.get_child(0) as AudioStreamPlayer
	_check(player.volume_db <= -80.0, "Voice mute")
	shell.notification(MainLoop.NOTIFICATION_APPLICATION_FOCUS_IN)
	_check(player.volume_db > -80.0, "Voice restore")
	revision = loader.view["screen_rev"]
	shell._process(0.1)
	_check(loader.view["screen_rev"] == revision, "Auto advanced during voice")
	var bus: AoiAudioBus = loader.audio
	var play: Dictionary = {"channel": "bgm", "source": "voice", "cue": "tone.wav"}
	bus.consume_commands(loader.bridge, [play])
	var music: AudioStreamPlayer = bus.get_child(-1) as AudioStreamPlayer
	bus.consume_commands(loader.bridge, [{"channel": "pause-bgm"}])
	_check(is_instance_valid(music) and music.stream_paused, "BGM pause")
	bus.consume_commands(loader.bridge, [{"channel": "resume-bgm"}])
	_check(is_instance_valid(music) and music == bus.get_child(-1) and not music.stream_paused, "BGM resume")
	bus.consume_commands(loader.bridge, [{"channel": "pause-bgm"}, play])
	_check(not is_instance_valid(music), "Paused BGM replacement")
	music = bus.get_child(-1) as AudioStreamPlayer
	bus.consume_commands(loader.bridge, [{"channel": "pause-bgm"}, {"channel": "stop-bgm"}])
	_check(not is_instance_valid(music), "Paused BGM stop")
	loader.audio.stop_channel("voice")
	_check(not loader.audio.is_channel_playing("voice"), "Voice stop")
	shell._process(0.02)
	_check(loader.last_event.get("target") == "tick" and loader.last_event.get("value") == 1, "Auto did not resume cleanly")
	while loader.pending > 0:
		await process_frame
	shell.free()
	await create_timer(0.15).timeout
	if not failed:
		print("SHELL INPUT PASS")
	quit(1 if failed else 0)
