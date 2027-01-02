class_name AoiViewportShell
extends Control

const MovieOverlay = preload("res://common/AoiMovieOverlay.gd")
const DebugOverlay = preload("res://common/AoiDebugOverlay.gd")
const Settings = preload("res://common/AoiShellSettings.gd")
const SKIP_INTERVAL: float = 1.0 / 25.0

var active_ui_lang: String = ""
var portable_base_dir: String = ""
var portable_config: Dictionary = {}
var discovered_assets: Dictionary = {}
var auto_boot: bool = true
var title_id: String = ""
var default_keys: Array[Key] = []
var key_actions: Array[String] = []
var keyboard_confirm_actions: Array[String] = []
var confirm_actions: Array[String] = ["advance"]
var cancel_actions: Array[String] = ["modal:cancel", "detail:close", "back"]
var option_actions: Array[String] = ["open:option"]
var active_tick_screens: Array[String] = []

var bridge: AoiBridge
var loader: BlueprintLoader
var movie: MovieOverlay
var debug_overlay: DebugOverlay
var settings: Settings
var show_title_banner: bool = true
var title_screen_id: String = "Title"
var streamer_on: bool = false
var skip_held: bool = false
var _skip_keys: Array[Key] = []
var _skip_elapsed: float = 0.0
var _tick_elapsed: float = 0.0
var _focused: bool = true
var _cursor_screen: String = ""
var _cursor_modal: Variant
var _cursor_page: Variant
var _idle: float = 0.0
var _fullscreen: Variant = null
var _dialogue: AoiTextBox
var _line_id: Variant
var _history_len: Variant

func apply_ui_lang(configured: Variant) -> String:
	if configured in ["zh", "ja", "en"]:
		active_ui_lang = str(configured)
	else:
		var locale: String = OS.get_locale().to_lower()
		active_ui_lang = "zh" if locale.begins_with("zh") else "ja" if locale.begins_with("ja") else "en"
	TranslationServer.set_locale(active_ui_lang)
	return active_ui_lang

func boot_portable(base_dir: String, setup: Dictionary = {}) -> String:
	if setup.is_empty():
		setup = JSON.parse_string(AoiBridge.new().load_portable_setup_json(base_dir))
	portable_config = setup.get("config", {})
	var _language: String = apply_ui_lang(portable_config.get("ui_lang"))
	if not setup["ok"]:
		return setup["error"]
	title_id = setup["detected_title"]
	portable_base_dir = base_dir
	discovered_assets = setup
	var tsv: String = setup["active_tsv_path"] if setup["active_tsv_path"] != null else ""
	var hd: String = setup["active_hd_dir"] if setup["active_hd_dir"] != null else ""
	return boot_shell(base_dir, str(setup["save_dir"]), tsv, hd, BlueprintData.flag(portable_config["streamer"]))

func apply_hd_pack(path: String) -> String:
	return loader.apply_update(bridge.set_hd_pack(path))

func apply_translations(path: String) -> String:
	return loader.apply_update(bridge.set_translations(path))

func boot_shell(game_dir: String, profile_dir: String, tsv_path: String, hd_dir: String, streamer: bool) -> String:
	if active_ui_lang.is_empty():
		var _language: String = apply_ui_lang(null)
	mouse_filter = MOUSE_FILTER_IGNORE
	streamer_on = streamer
	bridge = AoiBridge.new()
	var error: String = bridge.boot(title_id, game_dir, profile_dir, tsv_path, hd_dir, streamer)
	if not error.is_empty():
		return error
	loader = BlueprintLoader.new()
	# Only the shell uses gettext. Game text is resolved by the session.
	loader.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
	add_child(loader)
	if loader.rendered.connect(_sync_page) != OK:
		return "Could not connect page updates"
	movie = MovieOverlay.new()
	movie.loader = loader
	add_child(movie)
	settings = Settings.new()
	add_child(settings)
	loader.start(bridge)
	debug_overlay = DebugOverlay.new()
	add_child(debug_overlay)
	debug_overlay.attach(loader)
	return ""

# Run after reconciliation and before the new page's audio commands are consumed.
func _sync_page() -> void:
	var values: Dictionary = loader.view["values"]
	movie.sync(values)
	var button: AoiSpriteButton = _entry_button(values)
	if (button != null and _focused and get_window().has_focus()
			and not settings.backdrop.visible and movie.active_request_id < 0
			and DisplayServer.get_name() != "headless"):
		var viewport: Viewport = get_viewport()
		var bounds: Rect2 = viewport.get_visible_rect()
		var point: Vector2 = button.size * 0.5
		if values.has("cursor_offset"):
			var offset: Array = values["cursor_offset"]
			point = Vector2(BlueprintData.number(offset[0]), BlueprintData.number(offset[1]))
		var at: Vector2 = button.get_global_transform_with_canvas() * point
		if bounds.has_point(viewport.get_mouse_position()) and bounds.has_point(at):
			viewport.warp_mouse(at)
	settings.banner.visible = show_title_banner and loader.view["screen_id"] == title_screen_id
	var changed: bool = _line_id != values.get("line_id") or _history_len != values.get("history_len")
	if changed and _line_id != null and not loader.audio.keep_voice_on_advance:
		loader.audio.stop_channel("voice")
	loader.audio.keep_voice_on_advance = BlueprintData.flag(values.get("page_voice_keep", false))
	_line_id = values.get("line_id")
	_history_len = values.get("history_len")
	var roles: Dictionary = BlueprintData.dict(loader.blueprint.get("roles", {}))
	var box_id: String = str(roles.get("dialogue_box", ""))
	var box: AoiTextBox = null if box_id.is_empty() else loader.find_child(box_id, true, false) as AoiTextBox
	if box != null and (changed or box != _dialogue):
		var cps: float = BlueprintData.number(values.get("text_speed_cps", 0.0))
		box.start_reveal(0.0 if skip_held or BlueprintData.flag(values.get("skip_mode", false)) else cps)
	_dialogue = box

# Consume entry even when disabled or unfocused. Hover and tick renders must never recenter.
func _entry_button(values: Dictionary) -> AoiSpriteButton:
	var screen: String = loader.view["screen_id"]
	var modal: Variant = loader.view.get("modal")
	var page: Variant = values.get("cursor_page")
	var entering: bool = screen != _cursor_screen or page != _cursor_page or (modal != null and modal != _cursor_modal)
	_cursor_page = page
	_cursor_screen = screen
	_cursor_modal = modal
	if not entering or not values.has("cursor_target"):
		return null
	for node: Node in loader.find_children("*", "AoiSpriteButton", true, false):
		var button: AoiSpriteButton = node as AoiSpriteButton
		if button.disabled or not button.is_visible_in_tree():
			continue
		var args: Array = button.action.get_bound_arguments()
		if args.size() >= 2 and args[1] == values["cursor_target"]:
			return button
	return null

func _process(delta: float) -> void:
	if loader == null or loader.view.is_empty():
		return
	var view: Dictionary = loader.view
	if view.get("feedback") == "quit":
		get_tree().quit()
		return
	var values: Dictionary = view["values"]
	var fullscreen: bool = BlueprintData.flag(values.get("fullscreen", false))
	if _fullscreen != fullscreen:
		_fullscreen = fullscreen
		DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_FULLSCREEN if fullscreen else DisplayServer.WINDOW_MODE_WINDOWED)
	if settings.backdrop.visible:
		settings.sync_fullscreen()
		return
	var timeout: float = BlueprintData.number(values.get("cursor_hide_secs", 0.0))
	if _focused and timeout > 0.0:
		_idle += delta
		if _idle >= timeout and Input.mouse_mode == Input.MOUSE_MODE_VISIBLE:
			Input.set_mouse_mode(Input.MOUSE_MODE_HIDDEN)
	elif _idle > 0.0:
		_show_cursor()
	if movie.active_request_id >= 0:
		return
	var skipping: bool = BlueprintData.flag(values.get("skip_mode", false))
	if _dialogue != null:
		if skipping or skip_held:
			_dialogue.complete_reveal()
		else:
			_dialogue.step_reveal(delta)
	_tick(delta, values, skipping)

func _tick(delta: float, values: Dictionary, skipping: bool) -> void:
	var view: Dictionary = loader.view
	var avail: Array = view["available_actions"]
	if view.get("modal") != null:
		_tick_elapsed = 0.0
		_skip_elapsed = 0.0
		return
	if Input.is_mouse_button_pressed(MOUSE_BUTTON_LEFT):
		return
	if skip_held and avail.has("advance"):
		_tick_elapsed = 0.0
		if _has_choices() or not (BlueprintData.flag(values.get("skip_all", false)) or BlueprintData.flag(values.get("was_read", true))):
			_skip_elapsed = 0.0
			return
		_skip_elapsed += delta
		if _skip_elapsed >= SKIP_INTERVAL:
			_skip_elapsed = fmod(_skip_elapsed, SKIP_INTERVAL)
			loader.send("advance")
		return
	_skip_elapsed = 0.0
	var auto_mode: bool = BlueprintData.flag(values.get("auto_mode", false))
	var active: bool = view["screen_id"] in active_tick_screens or BlueprintData.flag(values.get("wait_active", false))
	var roles: Dictionary = BlueprintData.dict(loader.blueprint.get("roles", {}))
	for track: String in BlueprintData.array(roles.get("tick_tracks", [])):
		if BlueprintData.dict(view["tracks"]).has(track):
			active = true
			break
	if not avail.has("tick") or not (active or auto_mode or skipping):
		_tick_elapsed = 0.0
		return
	if auto_mode and not skipping and not skip_held and BlueprintData.flag(values.get("auto_voice_wait", false)) and loader.audio.is_channel_playing("voice"):
		return
	_tick_elapsed += delta
	var ticks: int = floori(_tick_elapsed * 60.0)
	if ticks > 0:
		_tick_elapsed -= ticks / 60.0
		loader.send("tick", ticks)

func _show_cursor() -> void:
	_idle = 0.0
	Input.set_mouse_mode(Input.MOUSE_MODE_VISIBLE)

func _notification(what: int) -> void:
	if what not in [NOTIFICATION_APPLICATION_FOCUS_OUT, NOTIFICATION_APPLICATION_FOCUS_IN]:
		return
	_focused = what == NOTIFICATION_APPLICATION_FOCUS_IN
	if not _focused:
		_skip_keys.clear()
		skip_held = false
		_show_cursor()
	if loader != null and not loader.view.is_empty():
		var values: Dictionary = loader.view["values"]
		loader.audio.set_focus_attenuation(0.0 if _focused else BlueprintData.number(values.get("inactive_audio_db", 0.0)))

func _exit_tree() -> void:
	_show_cursor()

func save_setting(key: String, value: Variant) -> void:
	if portable_base_dir.is_empty():
		settings.feedback("aoi.applied")
		return
	portable_config[key] = value
	var result: Dictionary = JSON.parse_string(bridge.save_portable_config_json(portable_base_dir, JSON.stringify(portable_config)))
	if result["ok"]:
		settings.feedback("aoi.saved")
	else:
		settings.feedback("aoi.save_error", str(result["error"]))

func toggle_streamer() -> void:
	streamer_on = not streamer_on
	var _snapshot: String = bridge.set_streamer(streamer_on)
	settings.streamer.set_pressed_no_signal(streamer_on)
	save_setting("streamer", streamer_on)

func toggle_fullscreen() -> void:
	if BlueprintData.array(loader.view["available_actions"]).has("ui:fullscreen"):
		loader.send("ui:fullscreen")

func toggle_settings() -> void:
	var opening: bool = not settings.backdrop.visible
	loader.focus_behavior_recursive = Control.FOCUS_BEHAVIOR_DISABLED if opening else Control.FOCUS_BEHAVIOR_INHERITED
	movie.set_process(not opening)
	movie.player.stream_paused = opening
	if opening:
		_show_cursor()
		_skip_keys.clear()
		skip_held = false
		_skip_elapsed = 0.0
		settings.open()
	else:
		settings.backdrop.hide()

func _input(event: InputEvent) -> void:
	if event is InputEventMouseMotion:
		_show_cursor()
	if loader == null or loader.view.is_empty():
		return
	if event is InputEventKey:
		var shortcut: Key = (event as InputEventKey).keycode
		if shortcut == KEY_F1 or (settings.backdrop.visible and shortcut == KEY_ESCAPE):
			get_viewport().set_input_as_handled()
			if event.is_pressed() and not event.is_echo():
				toggle_settings()
			return
		if settings.backdrop.visible and shortcut in [KEY_F9, KEY_F11]:
			get_viewport().set_input_as_handled()
			if event.is_pressed() and not event.is_echo():
				var _handled: bool = _key_pressed(shortcut)
			return
	if settings.backdrop.visible:
		# Let the GUI handle navigation and clicks before swallowing unused events.
		return
	if movie.active_request_id >= 0 and event.is_pressed():
		var skip: bool = false
		if event is InputEventMouseButton:
			skip = (event as InputEventMouseButton).button_index in [MOUSE_BUTTON_LEFT, MOUSE_BUTTON_RIGHT]
		elif event is InputEventKey:
			var code: Key = (event as InputEventKey).keycode
			var bindings: Array = BlueprintData.array(BlueprintData.dict(loader.view["values"]).get("key_bindings", []))
			skip = _key_action(code, bindings) in ["confirm", "cancel", "movie:skip"]
			if code == KEY_F9 and not event.is_echo():
				var _handled: bool = _key_pressed(code)
		get_viewport().set_input_as_handled()
		if skip and not event.is_echo():
			movie.skip()
		return
	if event is InputEventKey:
		var key: InputEventKey = event as InputEventKey
		if not key.pressed:
			_skip_keys.erase(key.keycode)
			skip_held = not _skip_keys.is_empty()
			if not skip_held:
				_skip_elapsed = 0.0
			return
		var slot: Variant = BlueprintData.dict(loader.view["values"]).get("keyconfig_listening")
		if slot != null:
			get_viewport().set_input_as_handled()
			var key_name: String = OS.get_keycode_string(key.keycode)
			if not key.echo and not key_name.is_empty():
				loader.send("keyconfig:rebind:%d" % BlueprintData.integer(slot), key_name)
	# GUI controls with STOP consume even secondary clicks before unhandled input.
	elif event is InputEventMouseButton and event.is_pressed() and (event as InputEventMouseButton).button_index == MOUSE_BUTTON_RIGHT:
		var hovered: Control = get_viewport().gui_get_hovered_control()
		if loader.view.get("modal") != null or (hovered != null and hovered.mouse_filter == MOUSE_FILTER_STOP):
			_unhandled_input(event)

func _unhandled_input(event: InputEvent) -> void:
	if settings != null and settings.backdrop.visible:
		get_viewport().set_input_as_handled()
		return
	if loader == null or loader.view.is_empty() or not event.is_pressed() or event.is_echo():
		return
	var handled: bool = false
	if event is InputEventMouseButton:
		match (event as InputEventMouseButton).button_index:
			MOUSE_BUTTON_LEFT:
				handled = _confirm()
			MOUSE_BUTTON_RIGHT:
				handled = _cancel(true)
	elif event is InputEventKey:
		handled = _key_pressed((event as InputEventKey).keycode)
	if handled:
		get_viewport().set_input_as_handled()

func _key_pressed(code: Key) -> bool:
	match code:
		KEY_F3:
			debug_overlay.toggle()
		KEY_F4:
			var _path: String = debug_overlay.dump_trace()
		KEY_F9:
			toggle_streamer()
		KEY_F11:
			toggle_fullscreen()
		_:
			var values: Dictionary = loader.view["values"]
			var action: String = _key_action(code, BlueprintData.array(values.get("key_bindings", [])))
			match action:
				"confirm":
					return _confirm(true)
				"cancel":
					return _cancel(false)
				"skip_hold":
					if not _skip_keys.has(code):
						_skip_keys.append(code)
					skip_held = true
				"open:option":
					return _send_first(option_actions)
				_:
					return not action.is_empty() and _send_first([action])
	return true

func _key_action(code: Key, bindings: Array) -> String:
	if code == KEY_CTRL:
		return "skip_hold"
	var key_name: String = OS.get_keycode_string(code)
	for i: int in bindings.size():
		if bindings[i] == key_name or bindings[i] == "Key" + key_name:
			if i < key_actions.size():
				return key_actions[i]
	var index: int = default_keys.find(code)
	if index >= 0 and index < key_actions.size() and (index >= bindings.size() or bindings[index] == null):
		return key_actions[index]
	var confirm_idx: int = key_actions.find("confirm")
	var cancel_idx: int = key_actions.find("cancel")
	if code in [KEY_SPACE, KEY_ENTER] and (confirm_idx < 0 or confirm_idx >= bindings.size() or bindings[confirm_idx] == null):
		return "confirm"
	if code == KEY_ESCAPE and (cancel_idx < 0 or cancel_idx >= bindings.size() or bindings[cancel_idx] == null):
		return "cancel"
	return ""

func _has_choices() -> bool:
	var lists: Dictionary = loader.view["lists"]
	var roles: Dictionary = BlueprintData.dict(loader.blueprint.get("roles", {}))
	var key: String = str(roles.get("choice_list", ""))
	return not key.is_empty() and not BlueprintData.array(lists.get(key, [])).is_empty()

func _confirm(keyboard: bool = false) -> bool:
	if loader.view.get("modal") != null:
		return false
	var values: Dictionary = loader.view["values"]
	if _dialogue != null and _dialogue.is_revealing() and BlueprintData.flag(values.get("click_all", true)):
		_dialogue.complete_reveal()
		return true
	if _has_choices():
		return false
	return (keyboard and _send_first(keyboard_confirm_actions, true)) or _send_first(confirm_actions, true)

func _cancel(mouse: bool) -> bool:
	var avail: Array = loader.view["available_actions"]
	var values: Dictionary = loader.view["values"]
	if loader.view.get("modal") != null and avail.has("modal:cancel"):
		loader.send("modal:cancel")
	elif avail.has("detail:close"):
		loader.send("detail:close")
	elif mouse and avail.has("ui:hide_box"):
		loader.send("ui:hide_box" if BlueprintData.flag(values.get("right_click_hide", true)) else "ui:skip")
	elif not mouse and avail.has("ui:hide_box") and not BlueprintData.flag(values.get("show_message_box", true)):
		loader.send("ui:hide_box")
	else:
		return _send_first(cancel_actions) or _send_first(option_actions)
	return true

func _send_first(actions: Array[String], confirming: bool = false) -> bool:
	var avail: Array = loader.view["available_actions"]
	for action: String in actions:
		if avail.has(action):
			if confirming and _line_id == null and not loader.audio.keep_voice_on_advance:
				loader.audio.stop_channel("voice")
			loader.send(action)
			return true
	return false
