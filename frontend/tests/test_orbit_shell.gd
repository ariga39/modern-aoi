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

func click(at: Vector2) -> void:
	move_to(at)
	for down: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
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
	tap(KEY_M)
	var second: int = BlueprintData.integer(values()["media_request_id"])
	check(second > first, "consecutive requests")
	var before: String = shell.bridge.observe_json()
	# A delayed player callback carries the old request ID, with a fresh UI revision.
	loader.send("movie:complete", first)
	check(before == shell.bridge.observe_json(), "stale completion")
	loader.send("movie:complete", second)
	check(values()["caption"] == "Credits", "current completion")

func run() -> void:
	var args: PackedStringArray = OS.get_cmdline_user_args()
	tmp = args[0]
	await boot("orbit")
	if args[1] == "save":
		await test_signal()
		await test_events()
		test_choices()
		test_media()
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
	await process_frame
	if not failed:
		print("ORBIT SHELL SAVED" if args[1] == "save" else "ORBIT SHELL PASS")
	quit(1 if failed else 0)
