extends SceneTree

const Shell = preload("res://common/AoiViewportShell.gd")
var shell: Shell
var loader: BlueprintLoader
var failed: bool = false
var tmp: String

func _initialize() -> void:
	run.call_deferred()
	if create_timer(20).timeout.connect(func() -> void: quit(2)) != OK:
		quit(2)

func check(ok: Variant, message: String) -> void:
	if ok != true:
		failed = true
		push_error(message)

func values() -> Dictionary:
	return loader.view["values"]

func key(code: Key, down: bool) -> void:
	var event: InputEventKey = InputEventKey.new()
	event.keycode = code
	event.pressed = down
	root.push_input(event, true)

func tap(code: Key) -> void:
	key(code, true)
	key(code, false)

func move_to(at: Vector2) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	root.push_input(motion, true)

func click(at: Vector2, button: MouseButton = MOUSE_BUTTON_LEFT) -> void:
	move_to(at)
	for down: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = button
		event.position = at
		event.pressed = down
		root.push_input(event, true)

func advance() -> void:
	if shell._dialogue != null and shell._dialogue.is_revealing():
		tap(KEY_Z)
	tap(KEY_Z)

func boot(id: String) -> void:
	shell = Shell.new()
	shell.title_id = id
	shell.key_actions = [
		"skip_hold", "cancel", "confirm", "receive", "parent", "dock", "vote", "films",
		"enable", "visit", "relay", "replay", "movie:skip", "save", "bind",
	]
	shell.cancel_actions = ["advance"]
	root.add_child(shell)
	var error: String = shell.boot_shell(tmp, tmp.path_join("profiles"), "", "", false)
	check(error.is_empty(), error)
	loader = shell.loader
	while loader.pending > 0:
		await process_frame
	await process_frame

func test_signal() -> void:
	check(loader.view["screen_id"] == "Lobby", "cold Orbit boot")
	tap(KEY_J)
	check(values()["keyconfig_listening"] == 2, "listen on confirm slot")
	tap(KEY_F1)
	tap(KEY_X)
	check(shell.settings.backdrop.visible and values()["keyconfig_listening"] == 2, "settings before key capture")
	tap(KEY_ESCAPE)
	tap(KEY_Z)
	check(values()["key_bindings"][2] == "Z", "rebound confirm")
	var at: Vector2 = Vector2(160, 190)
	move_to(at)
	check((loader.get_node("receive") as AoiSpriteButton).is_hovered(), "hover")
	click(at)
	check(loader.view["screen_id"] == "Briefing" and values()["history"] == [], "tick zero")
	var sound: AudioStreamPlayer = loader.audio.get_child(0) as AudioStreamPlayer
	check(sound.get_meta("source") == "chime" and sound.get_meta("channel") == "se" and sound.playing, "archive and mixer")
	check(is_equal_approx(sound.stream.get_length(), 2.0), "played the distinct archive sample")
	check(is_equal_approx((loader.get_node("panel_bg") as CanvasItem).modulate.a, 0.42), "panel opacity")
	for i: int in 4:
		await process_frame
	check(values()["elapsed"] == 4 and values()["caption"] == "" and values()["history"] == [], "four frames")
	await process_frame
	var box: AoiTextBox = loader.get_node("caption_box") as AoiTextBox
	check(values()["history"] == ["Signal acquired"] and box.is_revealing() and box.visible_characters == 1, "fifth tick")
	tap(KEY_F1)
	tap(KEY_Z)
	click(Vector2(20, 20))
	shell._process(1.0)
	check(box.visible_characters == 1 and values()["history_len"] == 1, "settings pause reveal")
	tap(KEY_F1)
	await create_timer(0.12).timeout
	check(box.visible_characters > 1 and box.is_revealing(), "typewriter cadence")
	tap(KEY_SPACE)
	check(box.is_revealing(), "default confirm disabled")
	tap(KEY_Z)
	check(not box.is_revealing() and values()["caption"] == "Signal acquired", "confirm reveals first")
	tap(KEY_F9)
	check(values()["caption"] == "[Hidden]" and values()["operator"] == "[Hidden]" and values()["history"] == ["[Hidden]"], "streamer values")
	check(shell._dialogue.text.contains("Hidden") and not sound.playing and sound.stream == null, "streamer presentation")
	check(shell.bridge.audio_allowed("se", "tone.wav") and not shell.bridge.audio_allowed("chime", "tone.wav"), "archive policy")
	await process_frame
	check(loader.audio.get_child_count() == 0, "muted players released")
	tap(KEY_F9)
	tap(KEY_ESCAPE)
	check(values()["history_len"] == 1, "default cancel disabled")
	tap(KEY_X)
	check(values()["caption"] == "Next", "cancel slot")
	advance()
	tap(KEY_R)
	key(KEY_S, true)
	check(shell.skip_held, "skip slot")
	for i: int in 3:
		await process_frame
	key(KEY_S, false)
	check(not shell.skip_held and values()["history_len"] == 3 and values()["caption"] == "Signal acquired", "skip once")
	advance()
	advance()

func test_events() -> void:
	tap(KEY_P)
	check(values()["local"] == 42 and values()["caption"] == "Calling", "parent entry")
	advance()
	tap(KEY_L)
	for i: int in 4:
		await process_frame
	check(values()["local"] == 7 and values()["caption"] == "", "nested wait")
	await process_frame
	check(values()["caption"] == "Relay", "nested resume")
	advance()
	check(values()["local"] == 42 and BlueprintData.array(values()["history"]).slice(-3) == ["Calling", "Relay", "Returned"], "restore parent and return PC")
	advance()
	tap(KEY_D)
	var before: String = shell.bridge.observe_json()
	tap(KEY_B)
	check(loader.last_event["target"] == "visit" and before == shell.bridge.observe_json(), "locked visit")
	tap(KEY_E)
	tap(KEY_B)
	check(values()["visits"] == 0 and values()["caption"] == "Welcome", "first visit")
	advance()
	check(loader.view["screen_id"] == "Lobby" and values()["visits"] == 1, "settle once")
	tap(KEY_B)
	check(values()["visits"] == 2 and BlueprintData.array(values()["history"]).count("Welcome") == 1, "no repeat")

func test_choices() -> void:
	tap(KEY_V)
	check(shell._has_choices(), "choice role")
	tap(KEY_Z)
	check(shell._has_choices(), "confirm cannot bypass choice")
	click(Vector2(160, 270))
	check(values()["global"] == 1 and shell._has_choices(), "global writeback")
	click(Vector2(160, 270))
	check(values()["caption"] == "Far", "branch selection")
	tap(KEY_K)
	check(loader.last_event["target"] == "save", "save checkpoint")
	advance()
	var read: Array = values()["read"]
	tap(KEY_Y)
	click(Vector2(160, 190))
	check(values()["caption"] == "Echo" and values()["vote"] == 0 and values()["global"] == 1 and values()["read"] == read, "replay isolation")
	advance()

func test_media() -> void:
	tap(KEY_F)
	var first: int = BlueprintData.integer(values()["media_request_id"])
	await process_frame
	await process_frame
	check(shell.movie.first_frame_shown and shell.movie.player.playing, "movie frame and PCM")
	if shell.movie.picture.texture != null:
		check(shell.movie.picture.texture.get_image().get_pixel(0, 0) == Color.RED, "decoded red frame")
	else:
		check(false, "missing movie texture")
	await RenderingServer.frame_post_draw
	var rendered: Image = root.get_texture().get_image()
	check(rendered.get_pixelv(rendered.get_size() / 2) == Color.RED, "movie above page layers")
	tap(KEY_F1)
	click(Vector2(20, 20))
	tap(KEY_Z)
	check(shell.settings.backdrop.visible and shell.movie.active_request_id == first and not shell.movie.is_processing(), "settings before movie input")
	tap(KEY_ESCAPE)
	var burst: PackedVector2Array = PackedVector2Array()
	var resized: int = burst.resize(32000)
	check(resized == OK, "audio burst allocation")
	shell.movie._feed_audio(burst)
	check(shell.movie._pending_pcm.size() == 16000 and shell.movie.last_error.is_empty(), "bounded audio backlog")
	await process_frame
	check(shell.movie.player.playing and shell.movie.active_request_id == first, "full audio buffer keeps playing")
	click(Vector2(160, 190))
	check(shell.movie._pending_pcm.is_empty(), "skip discards queued samples")
	check(loader.last_event["target"] == "movie:skip" and loader.last_event["value"] == first, "click skip ID")
	var second: int = BlueprintData.integer(values()["media_request_id"])
	check(second > first and shell.movie.active_request_id == second, "consecutive requests")
	var before: String = shell.bridge.observe_json()
	loader.send("movie:complete", first)
	check(before == shell.bridge.observe_json(), "stale completion")
	for i: int in 24:
		if shell.movie.active_request_id < 0:
			break
		await process_frame
	check(loader.last_event["target"] == "movie:complete" and loader.last_event["value"] == second, "natural completion ID")
	check(values()["caption"] == "Credits" and shell.movie.last_error.is_empty(), "natural completion")
	check(not shell.movie.player.playing and shell.movie.picture.texture == null, "movie resources released")
	advance()
	tap(KEY_F)
	tap(KEY_Z)
	tap(KEY_X)
	check(values()["caption"] == "Credits" and loader.last_event["target"] == "movie:skip", "confirm and cancel skip")
	advance()
	tap(KEY_F)
	click(Vector2(160, 190), MOUSE_BUTTON_RIGHT)
	check(loader.last_event["target"] == "movie:skip", "right click skips the first request")
	tap(KEY_F9)
	check(not shell.movie.player.playing and shell.movie.picture.texture == null, "policy change stops playback")
	await process_frame
	check(values()["caption"] == "Credits", "policy change releases movie boundary")

func panel_width() -> int:
	return (loader.get_node("panel_bg") as AoiSprite).texture.get_width()

func select_item(picker: OptionButton, index: int) -> void:
	picker.select(index)
	picker.item_selected.emit(index)

func test_settings() -> void:
	var ui: Shell.Settings = shell.settings
	await process_frame
	check(ui.banner.visible, "title entry")
	click(ui.entry.get_global_rect().get_center())
	check(ui.backdrop.visible, "entry opens settings")
	for i: int in 3:
		select_item(ui.language, i)
		await process_frame
		await process_frame
		var heading: String = ["Modern Aoi 设置", "Modern Aoi 設定", "Modern Aoi Settings"][i]
		check(tr("aoi.settings") == heading and ui.heading.text == heading and ui.entry.text.begins_with(heading), "translated settings and title")
		check(ui.compact.text == ["免费 · 仅限非商业用途", "非商用に限り無料", "Free for noncommercial use"][i], "localized free notice")
		check(ui.backdrop.get_global_rect().encloses(ui.card.get_global_rect()), "settings fit viewport")
	click(Vector2(160, 190))
	click(Vector2(20, 20), MOUSE_BUTTON_RIGHT)
	click(Vector2(20, 20), MOUSE_BUTTON_WHEEL_DOWN)
	tap(KEY_R)
	check(loader.view["screen_id"] == "Lobby" and ui.backdrop.visible, "modal input isolation")
	tap(KEY_F9)
	check(ui.streamer.button_pressed and shell.streamer_on, "shortcut updates toggle")
	var setup: Dictionary = JSON.parse_string(shell.bridge.load_portable_setup_json(tmp))
	check(setup["config"]["streamer"] and setup["config"]["ui_lang"] == "en", "portable language and streamer")
	click(ui.streamer.get_global_rect().get_center())
	check(not shell.streamer_on, "toggle updates policy")
	tap(KEY_F1)
	check(not ui.backdrop.visible, "F1 closes settings")
	loader.send("receive")
	check(not ui.banner.visible, "no banner outside title")
	tap(KEY_F1)
	shell._process(1.0)
	check(values()["elapsed"] == 0, "pause ticks")
	tap(KEY_ESCAPE)
	check(not ui.backdrop.visible, "Escape closes settings")
	loader.send("tick", 5)
	check(values()["caption"] == "Signal acquired" and panel_width() == 2560, "auto HD")
	var rev: Variant = loader.view["screen_rev"]
	tap(KEY_F1)
	select_item(ui.graphics, 1)
	select_item(ui.game_text, 1)
	setup = JSON.parse_string(shell.bridge.load_portable_setup_json(tmp))
	check(panel_width() == 1280 and values()["caption"] == "Connected", "live original graphics and translation")
	check(setup["config"]["graphics"] == "original" and setup["config"]["translation"] == "sample.tsv" and not setup["config"]["streamer"], "saved original graphics and translation")
	select_item(ui.graphics, 2)
	select_item(ui.game_text, 0)
	setup = JSON.parse_string(shell.bridge.load_portable_setup_json(tmp))
	check(panel_width() == 2560 and values()["caption"] == "Signal acquired" and loader.view["screen_rev"] == rev, "live HD and Japanese preserve progress")
	check(setup["config"]["graphics"] == "hd" and setup["config"]["translation"] == null, "saved HD and Japanese")
	var config_path: String = tmp.path_join("modern-aoi.toml")
	var original: String = FileAccess.get_file_as_string(config_path)
	var config: FileAccess = FileAccess.open(config_path, FileAccess.WRITE)
	check(config.store_string("schema_version = 2"), "write incompatible configuration")
	config.close()
	var info: Dictionary = JSON.parse_string(shell.bridge.runtime_info_json())
	check(info["config_error"] != null and info["hd_available"] and info["hd_active"], "active HD still reports config error")
	select_item(ui.graphics, 0)
	check(ui.status.text == tr("aoi.save_error") and FileAccess.get_file_as_string(config_path) == "schema_version = 2", "preserve incompatible configuration")
	config = FileAccess.open(config_path, FileAccess.WRITE)
	check(config.store_string(original), "restore fixture configuration")
	config.close()
	tap(KEY_F1)

func test_portable() -> void:
	var api: AoiBridge = AoiBridge.new()
	var previous_locale: String = TranslationServer.get_locale()
	var system_lang: String = OS.get_locale().left(2).to_lower()
	if system_lang not in ["zh", "ja"]:
		system_lang = "en"
	var explicit: String = "ja" if system_lang != "ja" else "zh"
	var config: Dictionary = {"title":"orbit", "ui_lang":explicit}
	var saved: Dictionary = JSON.parse_string(api.save_portable_config_json(tmp, JSON.stringify(config)))
	check(saved["ok"], "save portable configuration")
	var rejected: Dictionary = JSON.parse_string(api.save_portable_config_json(tmp, JSON.stringify({"schema_version":2})))
	check(not rejected["ok"], "reject future config before replacing file")
	shell = Shell.new()
	shell.title_screen_id = "Lobby"
	root.add_child(shell)
	var error: String = shell.boot_portable(tmp)
	check(error.is_empty(), error)
	if not error.is_empty():
		shell.free()
		return
	loader = shell.loader
	check(shell.active_ui_lang == explicit and TranslationServer.get_locale() == explicit, "configured UI language")
	await test_settings()
	var hd: String = shell.discovered_assets["hd_dir"]
	var tsv: String = shell.discovered_assets["available_translations"][0]["path"]
	shell.portable_config["translation"] = "sample.tsv"
	saved = JSON.parse_string(api.save_portable_config_json(tmp, JSON.stringify(shell.portable_config)))
	check(saved["ok"], "round trip loaded config " + str(saved.get("error", "")))
	var loaded: Dictionary = JSON.parse_string(api.load_portable_setup_json(tmp))
	check(loaded["active_tsv_path"] == tsv, "resolve saved translation")
	var rev: Variant = loader.view["screen_rev"]
	check(values()["caption"] == "Signal acquired" and panel_width() == 2560, "HD after failed save")
	check(shell.apply_hd_pack("").is_empty() and panel_width() == 1280, "original texture")
	var original: Dictionary = JSON.parse_string(shell.bridge.runtime_info_json())
	check(not original["hd_active"] and original["hd_available"], "original mode retains pack discovery")
	shell.portable_config["hd_path"] = "missing"
	saved = JSON.parse_string(api.save_portable_config_json(tmp, JSON.stringify(shell.portable_config)))
	check(saved["ok"], "configure missing pack")
	original = JSON.parse_string(shell.bridge.runtime_info_json())
	check(not original["hd_available"], "configured pack overrides default")
	tap(KEY_F1)
	check(shell.settings.graphics.is_item_disabled(2) and shell.settings.availability.text.contains("missing"), "unavailable HD disabled with configured location")
	tap(KEY_ESCAPE)
	check(shell.apply_hd_pack(hd).is_empty() and panel_width() == 2560, "restored HD texture")
	check(shell.apply_translations(tsv).is_empty(), "load translation")
	check((loader.get_node("caption_box") as AoiTextBox).get_parsed_text() == "Connected", "live caption")
	var info: String = shell.bridge.runtime_info_json()
	var metadata: Dictionary = JSON.parse_string(info)
	check(metadata["hd_available"], "live pack overrides missing configured pack")
	check(metadata["available_translations"] == shell.discovered_assets["available_translations"], "runtime translation list")
	check(metadata["hd_active"] and metadata["hd_path"] == hd and metadata["translation_path"] == tsv, "live paths")
	var stamp: Dictionary = loader.token()
	var texture: Texture2D = (loader.get_node("panel_bg") as AoiSprite).texture
	check(not shell.apply_hd_pack(tmp.path_join("missing")).is_empty(), "reject missing pack")
	check(not shell.apply_translations(tmp.path_join("missing.tsv")).is_empty(), "reject missing TSV")
	check(not shell.apply_translations(tmp.path_join("broken.tsv")).is_empty(), "reject malformed TSV")
	check(shell.bridge.runtime_info_json() == info and loader.token() == stamp, "rollback metadata")
	check((loader.get_node("panel_bg") as AoiSprite).texture == texture and values()["caption"] == "Connected", "rollback view")
	check(shell.apply_translations("").is_empty() and values()["caption"] == "Signal acquired", "original dialogue")
	check(loader.view["screen_rev"] == rev and values()["history"] == ["Signal acquired"], "preserve progress")
	loader.send("advance")
	check(values()["caption"] == "Next", "resume VM")
	loader.audio.stop_all()
	shell.free()
	await process_frame
	saved = JSON.parse_string(api.save_portable_config_json(tmp, JSON.stringify({"title":"orbit"})))
	check(saved["ok"], "unset UI language")
	shell = Shell.new()
	root.add_child(shell)
	check(shell.boot_portable(tmp).is_empty(), "boot with system language")
	check(shell.active_ui_lang == system_lang and TranslationServer.get_locale() == system_lang, "system UI language")
	shell.free()
	TranslationServer.set_locale(previous_locale)
	await process_frame

func run() -> void:
	var args: PackedStringArray = OS.get_cmdline_user_args()
	tmp = args[0]
	if args[1] == "save":
		await test_portable()
	await boot("orbit")
	if args[1] == "save":
		await test_signal()
		await test_events()
		test_choices()
		await test_media()
	elif args[1] == "broken":
		advance()
		tap(KEY_F)
		for i: int in 2:
			var request: int = shell.movie.active_request_id
			check(request >= 0 and not shell.movie.last_error.is_empty(), "invalid movie error")
			await process_frame
			check(loader.last_event["target"] == "movie:complete" and loader.last_event["value"] == request, "error completion")
		check(values()["caption"] == "Credits" and not shell.movie.visible, "broken movies released")
	else:
		check(values()["caption"] == "Far" and values()["global"] == 1 and values()["visits"] == 2, "cold Orbit slot zero")
		advance()
		tap(KEY_F)
		tap(KEY_M)
		tap(KEY_M)
		check(values()["caption"] == "Credits", "new state before failed save")
		var before: String = shell.bridge.observe_json()
		tap(KEY_K)
		check(loader.last_event["target"] == "save" and shell.bridge.observe_json() == before, "locked slot rollback")
		shell.free()
		await process_frame
		await boot("synthetic")
		check(values()["commits"] == 2 and values()["note"] == "Enter", "independent synthetic slot zero")
	shell.free()
	# Fixed FPS advances simulation time independently of the Dummy mixer.
	var deadline: int = Time.get_ticks_msec() + 150
	while Time.get_ticks_msec() < deadline:
		await process_frame
	if not failed:
		print({"save":"ORBIT SHELL SAVED", "reload":"ORBIT SHELL PASS", "broken":"ORBIT MEDIA ERRORS PASS"}[args[1]])
	quit(1 if failed else 0)
