extends SceneTree

const UPPER: Vector2 = Vector2(200, 120)
var shell: AoiViewportShell
var loader: BlueprintLoader

func _initialize() -> void:
	_run.call_deferred()

func _move(at: Vector2) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	root.push_input(motion, true)

func _click(at: Vector2, button: MouseButton = MOUSE_BUTTON_LEFT) -> void:
	_move(at)
	for down: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.position = at
		event.button_index = button
		event.pressed = down
		root.push_input(event, true)

func _button(target: String) -> bool:
	for node: Node in loader.find_children("*", "AoiSpriteButton", true, false):
		var button: AoiSpriteButton = node as AoiSpriteButton
		if button.is_visible_in_tree() and not button.disabled and button.action.get_bound_arguments()[1] == target:
			_click(button.get_global_rect().get_center())
			return loader.last_event.get("target") == target
	return false

func _key(code: Key, pressed: bool) -> void:
	var event: InputEventKey = InputEventKey.new()
	event.keycode = code
	event.pressed = pressed
	root.push_input(event, true)

func _history() -> int:
	return BlueprintData.integer(loader.view["values"]["history_len"])

func _control(id: String) -> Control:
	return loader.find_child(id, true, false) as Control

func _duplicate_backing(frame: AoiSprite) -> bool:
	var backing: AtlasTexture = frame.texture as AtlasTexture
	if backing == null:
		return true
	for node: Node in loader.find_children("*", "Control", true, false):
		var control: Control = node as Control
		if control == frame or not control.is_visible_in_tree() or not control.get_global_rect().intersects(frame.get_global_rect()):
			continue
		var texture: Texture2D
		if control is AoiSpriteButton:
			texture = (control as AoiSpriteButton).texture_normal
		elif control is AoiSprite:
			texture = (control as AoiSprite).texture
		if texture is AtlasTexture:
			texture = (texture as AtlasTexture).atlas
		if texture == backing.atlas and control.modulate.a * control.self_modulate.a >= 0.99:
			return true
	return false

func _backing_changed(low: Image, high: Image) -> bool:
	if low == null or high == null or low.is_empty() or low.get_size() != high.get_size():
		return false
	var difference: float = 0.0
	var samples: int = 0
	var transform: Transform2D = root.get_final_transform()
	for y: int in range(590, 660, 4):
		for x: int in range(400, 1050, 4):
			var point: Vector2i = Vector2i(transform * Vector2(x, y))
			if not Rect2i(Vector2i.ZERO, low.get_size()).has_point(point):
				return false
			var delta: Color = low.get_pixelv(point) - high.get_pixelv(point)
			difference += absf(delta.r) + absf(delta.g) + absf(delta.b)
			samples += 3
	print("Dialogue mean RGB difference: ", difference * 255.0 / samples)
	return difference / samples > 4.0 / 255.0

func _opacity() -> String:
	var line: Variant = loader.view["values"]["line_id"]
	var tracks: Dictionary = BlueprintData.dict(loader.view["tracks"]).duplicate(true)
	var read_pixels: bool = DisplayServer.get_name() != "headless"
	var low: Image
	if read_pixels:
		await RenderingServer.frame_post_draw
		low = root.get_texture().get_image()
	if not _button("open:option") or loader.view["screen_id"] != "OptionWnd":
		return "Could not open options during dialogue"
	if not _button("opt:alpha:4") or BlueprintData.dict(loader.view["values"]).get("opt:alpha:4") != true:
		return "Opaque setting did not apply"
	_click(Vector2(100, 100), MOUSE_BUTTON_RIGHT)
	if loader.view["screen_id"] != "MessageWnd" or BlueprintData.dict(loader.view["values"]).get("line_id") != line or loader.view["tracks"] != tracks:
		return "Options changed the opening line or stage"
	var frame: Control = _control("frame")
	var dialogue: AoiTextBox = _control("dialogue") as AoiTextBox
	if frame == null or not is_equal_approx(frame.modulate.a, 1.0) or dialogue == null:
		return "Missing opaque message frame or dialogue"
	if dialogue.is_revealing():
		_click(UPPER)
		if BlueprintData.dict(loader.view["values"]).get("line_id") != line or dialogue.is_revealing():
			return "Could not restore the fully revealed opening line"
	if read_pixels:
		await RenderingServer.frame_post_draw
		if not _backing_changed(low, root.get_texture().get_image()):
			return "Message backing did not change by more than 4 RGB levels"
	return ""

func _intel() -> Dictionary:
	var values: Dictionary = loader.view["values"]
	var intel: Dictionary = {}
	for key: String in values:
		if key.begins_with("pin_info_"):
			# The sprite index packs selection into the low bit.
			intel[key] = BlueprintData.integer(values[key]) >> 1
	return intel

func _gather(expect_intro: bool) -> String:
	var date: String = BlueprintData.dict(loader.view["values"]).get("calendar_date", "")
	var intel: Dictionary = _intel()
	if date.is_empty() or intel.is_empty():
		return "Office is missing the date or building intel"
	for visit: int in 2:
		var intro: bool = expect_intro and visit == 0
		var before: int = _history()
		if not _button("office:tab_gather"):
			return "Gather tab did not receive the click"
		if intro and loader.view["screen_id"] != "MessageWnd":
			return "First Gather visit skipped the tutorial"
		if not intro and loader.view["screen_id"] != "OfficeGatherMap":
			return "Expected immediate Gather entry without a tutorial"
		var lines: int = 0
		var deadline: int = Time.get_ticks_msec() + 30000
		while loader.view["screen_id"] == "MessageWnd" and Time.get_ticks_msec() < deadline:
			if BlueprintData.dict(loader.view["values"]).has("line_id"):
				lines = _history() - before
			_click(UPPER)
			await process_frame
		if intro and lines <= 0:
			return "Gather tutorial showed no dialogue lines"
		if not intro and _history() != before:
			return "Unexpected Gather dialogue on direct entry"
		if loader.view["screen_id"] != "OfficeGatherMap" or BlueprintData.dict(loader.view["variants"]).get("mode") != "gather":
			return "Gather entry did not reach the map in gather mode"
		if BlueprintData.dict(loader.view["values"]).get("calendar_date") != date or _intel() != intel:
			return "Gather entry changed the week or building intel"
		if visit == 0:
			_click(UPPER, MOUSE_BUTTON_RIGHT)
			if loader.view["screen_id"] != "OfficeWnd" or loader.last_event.get("target") != "back":
				return "Gather back did not return to the office"
			if BlueprintData.dict(loader.view["values"]).get("calendar_date") != date or _intel() != intel:
				return "Returning to the office changed the week or building intel"
	return ""

func _landmark() -> String:
	for node: Node in loader.find_children("hit", "AoiSpriteButton", true, false):
		var pin: AoiSpriteButton = node as AoiSpriteButton
		if not pin.is_visible_in_tree() or pin.disabled or pin.get_meta("selected", false):
			continue
		var target: String = pin.action.get_bound_arguments()[1]
		if not target.begins_with("office:select:"):
			continue
		var at: Vector2 = pin.get_global_rect().get_center()
		if not root.get_visible_rect().has_point(at):
			continue
		var hover: String = "office:hover:" + target.trim_prefix("office:select:")
		_move(at)
		await process_frame
		if loader.last_event.get("target") != hover or loader.view["screen_id"] != "OfficeGatherMap":
			return "Landmark hover did not stay on the map: " + hover
		if BlueprintData.dict(loader.view["variants"]).get("preview") != "on" or _control("preview_panel") == null:
			return "Landmark hover did not show a preview"
		_click(at)
		if loader.last_event.get("target") != target or loader.view["screen_id"] != "OfficeGatherMap":
			return "First landmark click did not stay on the map"
		if not is_instance_valid(pin) or not pin.get_meta("selected", false):
			return "First click did not select the landmark"
		_click(at)
		if loader.last_event.get("target") != target or loader.view["screen_id"] != "OfficeMapView":
			return "Second landmark click did not open the map view"
		return ""
	return "No open landmark found"

func _start_game() -> String:
	if not _button("route:new_game") or loader.view["screen_id"] != "CalendarTransition":
		return "Start must show the week transition before dialogue"
	if not BlueprintData.dict(loader.view["values"]).has("history_len") or _history() != 0:
		return "Week transition expected empty dialogue history"
	_click(Vector2(120, 120))
	if loader.view["screen_id"] != "MessageWnd" or not BlueprintData.dict(loader.view["values"]).has("line_id"):
		return "Week transition did not resume the opening line"
	return ""

func _office_tutorial() -> String:
	if loader.view["screen_id"] == "Logo":
		_click(UPPER)
	var failure: String = _start_game()
	if not failure.is_empty():
		return failure
	var deadline: int = Time.get_ticks_msec() + 90000
	while loader.view["screen_id"] == "MessageWnd" and Time.get_ticks_msec() < deadline:
		_click(UPPER)
		await process_frame
	if loader.view["screen_id"] != "OfficeWnd":
		return "Opening dialogue did not reach OfficeWnd"
	return await _gather(true)

func _play() -> String:
	if loader.view["screen_id"] != "Logo":
		return "Cold boot expected Logo, got " + str(loader.view["screen_id"])
	if not loader.audio.is_channel_playing("se") or loader.audio.get_child(0).get_meta("source") != "logo":
		return "Missing logo sound"
	_click(UPPER)
	if loader.view["screen_id"] != "Title" or not loader.audio.is_channel_playing("bgm"):
		return "Logo skip did not reach Title with BGM"
	var music: AudioStreamPlayer = loader.audio.get_child(0) as AudioStreamPlayer
	if music.get_meta("channel") != "bgm" or music.get_meta("cue") != "2":
		return "Unexpected title music"
	loader.send("title:hover:1")
	if not _button("open:option") or loader.view["screen_id"] != "OptionWnd":
		return "Could not open options from Title"
	loader.send("option:keyconfig")
	loader.send("keyconfig:binding:3")
	_key(KEY_X, true)
	_key(KEY_X, false)
	loader.send("keyconfig:apply")
	loader.send("back")
	loader.send("open:load")
	_key(KEY_X, true)
	_key(KEY_X, false)
	if loader.last_event.get("target") != "nav:right" or loader.view["lists"]["slots"][0]["instance_id"] != "slot_10":
		return "Rebound key did not advance the save page"
	loader.send("back")
	loader.send("open:option")
	for target: String in ["opt:text_speed:4", "opt:alpha:0", "opt:skip:all"]:
		if not _button(target) or loader.view["values"][target] != true:
			return "Option did not apply: " + target
	_click(Vector2(100, 100), MOUSE_BUTTON_RIGHT)
	if loader.view["screen_id"] != "Title":
		return "Blank right click did not return to Title"
	if not is_instance_valid(music) or not music.playing:
		return "Title music restarted"
	if OS.get_cmdline_user_args().has("--boot-media"):
		return ""
	var opening: String = _start_game()
	if not opening.is_empty():
		return opening
	var frame: AoiSprite = _control("frame") as AoiSprite
	var dialogue: AoiTextBox = _control("dialogue") as AoiTextBox
	if frame == null or not is_equal_approx(frame.modulate.a, 0.35):
		return "Incorrect message opacity"
	if not frame.is_visible_in_tree() or _duplicate_backing(frame):
		return "Missing message backing or duplicate opaque frame"
	if dialogue == null or not dialogue.is_visible_in_tree() or not dialogue.is_revealing():
		return "Slow reveal did not start"
	var before: int = _history()
	_click(UPPER)
	if dialogue.is_revealing() or _history() != before:
		return "First upper click did not finish only the reveal"
	var failure: String = await _opacity()
	if not failure.is_empty():
		return failure
	_click(UPPER)
	if _history() != before + 1:
		return "Second upper click did not advance one line"

	before = _history()
	_key(KEY_CTRL, true)
	# A fast renderer can finish 300 frames before three timed skips.
	var skip_deadline: int = Time.get_ticks_msec() + 1000
	while Time.get_ticks_msec() < skip_deadline:
		await process_frame
		if _history() >= before + 3:
			break
	_key(KEY_CTRL, false)
	if _history() < before + 3:
		return "Holding Ctrl did not advance multiple lines"
	before = _history()
	await create_timer(0.20).timeout
	if _history() != before:
		return "Releasing Ctrl did not stop skipping"

	var pair_seen: bool = false
	var face_seen: bool = false
	var deadline: int = Time.get_ticks_msec() + 90000
	_key(KEY_CTRL, true)
	while loader.view["screen_id"] == "MessageWnd" and Time.get_ticks_msec() < deadline:
		var tracks: Dictionary = loader.view["tracks"]
		if tracks.has("face"):
			var face: Control = _control("face")
			if face == null or not face.is_visible_in_tree() or not (_control("frame").z_index < face.z_index and face.z_index < _control("dialogue").z_index):
				return "Face is outside the message layers"
			face_seen = true
		if not pair_seen and tracks.has("portrait_1"):
			var left: Control = _control("portrait_0")
			var right: Control = _control("portrait_1")
			if left == null or right == null or not left.is_visible_in_tree() or not right.is_visible_in_tree() or absf(left.position.x - right.position.x) < 200.0:
				return "Standing portraits missing or overlapping"
			pair_seen = true
		await process_frame
	_key(KEY_CTRL, false)
	if not face_seen:
		return "No speaker face reached"
	if not pair_seen:
		return "No two-character line reached"
	if loader.view["screen_id"] != "OfficeWnd":
		return "Opening dialogue did not reach OfficeWnd"
	failure = await _gather(true)
	if not failure.is_empty():
		return failure
	failure = await _landmark()
	if not failure.is_empty():
		return failure
	for expected: bool in [true, false]:
		_key(KEY_F3, true)
		_key(KEY_F3, false)
		if shell.debug_overlay.visible != expected:
			return "F3 did not toggle the overlay"
	return ""

func _run() -> void:
	var args: PackedStringArray = OS.get_cmdline_user_args()
	if args.size() < 2:
		push_error("Expected game and temporary profile directories")
		quit(1)
		return
	var scene: PackedScene = load("res://titles/kaitou/main.tscn") as PackedScene
	shell = scene.instantiate() as AoiViewportShell
	root.add_child(shell)
	loader = shell.loader
	await process_frame
	var failure: String = "Boot failed"
	if loader != null:
		# Keep the shell's TSV, HD and streamer arguments in their original positions.
		if args.size() >= 6 and args[5] == "--office-tutorial":
			failure = await _office_tutorial()
		else:
			failure = await _play()
		if shell.skip_held:
			_key(KEY_CTRL, false)
		while loader.pending > 0:
			await process_frame
		loader.audio.stop_all()
	shell.free()
	# Allow the audio mixer to release pending stream playbacks before shutdown.
	await create_timer(0.5).timeout
	if failure.is_empty():
		print("KAITOU_PLAY_SHELL_PASS")
	else:
		printerr("KAITOU_PLAY_SHELL_FAIL: ", failure)
	quit(0 if failure.is_empty() else 1)
