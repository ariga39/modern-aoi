extends SceneTree

var loader: BlueprintLoader
var bridge: AoiBridge
var failed: bool = false
var tmp: String
var out: String

func _initialize() -> void:
	run.call_deferred()
	if create_timer(15).timeout.connect(func() -> void: quit(2)) != OK:
		quit(2)

func check(ok: Variant, message: String) -> void:
	if ok != true:
		failed = true
		push_error(message)

func boot() -> void:
	bridge = AoiBridge.new()
	var err: String = bridge.boot("synthetic", tmp, tmp.path_join("profiles"), "", tmp.path_join("hd"), false)
	check(err.is_empty(), err)
	loader = BlueprintLoader.new()
	root.add_child(loader)
	loader.start(bridge)

func mouse(at: Vector2, down: bool) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	root.push_input(motion, true)
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.position = at
	event.pressed = down
	root.push_input(event, true)

func click(at: Vector2) -> void:
	mouse(at,true)
	mouse(at,false)

func settled() -> void:
	while loader.pending > 0:
		await process_frame
	await RenderingServer.frame_post_draw

func same_rect(actual: Array, expected: Array) -> bool:
	for i: int in 4:
		if actual[i] != expected[i]:
			print("geometry mismatch ", actual, expected)
			return false
	return true

func gate() -> bool:
	var rows: Array = JSON.parse_string(loader.dump_visible_geometry_json())
	var expected: Dictionary = {
		"backdrop":[0,0,1280,720], "double":[544,164,204,270], "quad":[780,164,204,270],
		"edit":[780,510,188,58], "listen":[72,604,188,58], "gain":[72,520,422,32],
		"digits":[540,518,44,36], "records":[1020,164,230,424], "light":[1192,56,16,16],
		"heading":[74,46,696,58],
	}
	var cards: Array[int] = [72,308]
	for row: Dictionary in rows:
		if row["unauthorized"]:
			return false
		if not row["visible"]:
			continue
		var path: String = row["path"]
		var rect: Array = row["rect"]
		if expected.has(path):
			if not same_rect(rect, BlueprintData.array(expected[path])):
				return false
			if not expected.erase(path):
				return false
		elif path.ends_with("/card"):
			if BlueprintData.integer(rect[0]) not in cards or not same_rect(rect, [BlueprintData.integer(rect[0]),164,204,270]):
				return false
			cards.erase(BlueprintData.integer(rect[0]))
	return expected.is_empty() and cards.is_empty()

func strip_piece(w: int, h: int) -> Dictionary:
	var image: Image = Image.create_empty(w, h, false, Image.FORMAT_RGBA8)
	return {"texture": ImageTexture.create_from_image(image), "logical_w": w, "logical_h": h, "source_kind": "fixture"}

func check_popup_regions(panel: Dictionary, origin: Vector2) -> void:
	var popup: AoiNineSlicePopup = AoiNineSlicePopup.new()
	var pieces: Array[Dictionary] = [
		panel, strip_piece(1280, 16), strip_piece(16, 720), strip_piece(1280, 16), strip_piece(16, 720),
	]
	var rule: Dictionary = {
		"rule": "NineSliceMargins", "x": 468, "y": 296, "w": 344, "h": 128,
		"margin_l": 16, "margin_t": 16, "margin_r": 16, "margin_b": 16,
	}
	popup.bind_popup({"placement": rule, "edge_strips": true, "input_box": null}, pieces, {})
	var regions: Array[Rect2] = [
		Rect2(origin, Vector2(344, 128)), Rect2(0, 0, 328, 16), Rect2(0, 0, 16, 112),
		Rect2(952, 0, 328, 16), Rect2(0, 608, 16, 112),
	]
	for i: int in regions.size():
		var tile: AoiSprite = popup.get_child(i) as AoiSprite
		var atlas: AtlasTexture = tile.texture as AtlasTexture
		check(atlas.region == regions[i], "Popup piece %d expected %s, got %s" % [i, regions[i], atlas.region])
	popup.free()

func check_variant_dim() -> void:
	var button: AoiSpriteButton = loader.get_node("double") as AoiSpriteButton
	var inactive: Dictionary = loader.view.duplicate()
	inactive["available_actions"] = ["open"]
	loader.render(inactive)
	check(loader.dim_z == RenderingServer.CANVAS_ITEM_Z_MIN, "Inactive variant cast a shade")
	check(not loader.behind_dim(button) and button.disabled and button.modulate != Color.WHITE, "Inactive overlay lost disabled tint")

	loader.send("open")
	var shade: Control = loader.get_node("overlay/shade") as Control
	var panel: Control = loader.get_node("overlay/editor") as Control
	check(loader.dim_z == 20, "Expected overlay z 10 plus shade z 10")
	check(loader.behind_dim(button) and button.disabled and button.modulate == Color.WHITE, "Backdrop shaded twice")
	check(not loader.behind_dim(shade) and not loader.behind_dim(panel), "Shade affected controls at or above it")
	loader.send("cancel")
	check(loader.dim_z == RenderingServer.CANVAS_ITEM_Z_MIN, "Closed variant retained its shade")

func check_battle_retirement() -> void:
	const BoardView = preload("res://titles/maken/battle_map.gd")
	var board: BoardView = BoardView.new()
	root.add_child(board)
	board.set_process(false)
	var idle: Dictionary = {"archive":"art", "entry":"idle.agf", "frames":[0]}
	var defeat: Dictionary = {"archive":"art", "entry":"glow.agf", "frames":[0,0,0]}
	var unit: Dictionary = {"slot":"1", "instance":"1/0", "pos":[200,200], "serial":0,
		"phase":"idle", "layers":[idle], "motion":[], "defeat":defeat}
	var before: Dictionary = {"id":1, "raster":{"archive":"art", "entry":"background.agf"},
		"background":null, "tiles":[], "rooms":[], "player":1, "kills":0, "sprites":[unit]}
	board.bind(loader, before)
	board._process(0.06)
	var after: Dictionary = before.duplicate(true)
	after["kills"] = 1
	after["sprites"][0]["instance"] = "1/1"
	after["sprites"][0]["pos"] = [300,200]
	board.bind(loader, after)
	board.bind(loader, after)
	await RenderingServer.frame_post_draw
	check(board.defeats.size() == 1 and board.starts.keys() == ["1/1"], "Reused slot lost its defeat")
	check(board.images.has("art/glow.agf") and board.images.has("art/idle.agf"), "Missing battle layers")
	board._process(0.19)
	await RenderingServer.frame_post_draw
	check(board.defeats.size() == 1, "Defeat ended before three full intervals")
	board._process(0.02)
	await RenderingServer.frame_post_draw
	check(board.defeats.is_empty() and not board.images.has("art/glow.agf"), "Retired texture retained")
	board.free()

func check_track_scale() -> void:
	var sprite: AoiSprite = AoiSprite.new()
	loader.apply_track(sprite, "portrait_0", {}, {"track_scale:portrait_0": 0.75})
	check(sprite.scale == Vector2(0.75, 0.75), "Scalar portrait scale must apply to both axes")
	loader.apply_track(sprite, "actor_0", {}, {"track_scale:actor_0": [1.25, 0.5]})
	check(sprite.scale == Vector2(1.25, 0.5), "Track zoom must preserve independent axes")
	loader.apply_track(sprite, "actor_0", {}, {})
	check(sprite.scale == Vector2.ONE, "Reused track retained its previous scale")
	sprite.free()

func run() -> void:
	var args: PackedStringArray = OS.get_cmdline_user_args()
	tmp = args[0]
	out = args[1]
	if args[2] == "invalid":
		bridge = AoiBridge.new()
		var error: String = bridge.boot("synthetic", tmp, tmp.path_join("profiles"), "", tmp.path_join("hd"), false)
		check(error == "invalid fixture state", "invalid state accepted")
		if not failed:
			print("MOLD2 REJECTED")
		quit(1 if failed else 0)
		return
	boot()
	if args[2] == "save":
		check_track_scale()
		check_popup_regions(strip_piece(1280, 720), Vector2(468, 296))
		check_popup_regions(strip_piece(400, 200), Vector2(56, 72))
		check_popup_regions(strip_piece(344, 128), Vector2.ZERO)
		check(loader.pending > 0, "missing initial asynchronous requests")
		loader.send("flip")
		await settled()
		check(loader.dropped == 12, "first-page callbacks were not rejected")
		loader.send("flip")
	await settled()
	if args[2] == "reload":
		await verify_reload()
		return
	await check_battle_retirement()
	check_variant_dim()
	check(gate(), "geometry")
	var cards: Control = loader.get_node("cards") as Control
	cards.position.x += 1
	check(not gate(), "shift undetected")
	cards.position.x -= 1
	var double: AoiSpriteButton = loader.get_node("double") as AoiSpriteButton
	loader.remove_child(double)
	check(not gate(), "missing control undetected")
	loader.add_child(double)
	var bad: ColorRect = ColorRect.new()
	loader.add_child(bad)
	check(not gate(), "unauthorized ColorRect")
	bad.free()
	check(gate(), "gate did not recover")
	var instances: Dictionary = cards.get_meta("instances")
	var b: Control = instances["inst_b"]
	var card: AoiSpriteButton = b.get_node("card") as AoiSpriteButton
	var quad: AoiSpriteButton = loader.get_node("quad") as AoiSpriteButton
	var scale: int = 1
	for button: AoiSpriteButton in [card,double,quad]:
		check(button.size == Vector2(204,270) and button.texture_click_mask.get_size() == Vector2i(204,270)*scale, "scale")
		check(button._has_point(Vector2(0,135)) and not button._has_point(Vector2.ZERO), "mask")
		scale *= 2
	var list: AoiScrollList = loader.get_node("records") as AoiScrollList
	list.scroll_vertical = 80
	card.grab_focus()
	click(Vector2(384,240))
	check(card.get_meta("selected"), "selection not bound")
	var stale: Callable = card.action
	loader.send("reorder")
	check(b == cards.get_child(0) and card.get_meta("selected") and card.has_focus() and list.scroll_vertical == 80, "keyed reorder")
	var rev: int = BlueprintData.integer(loader.view["screen_rev"])
	stale.call()
	check(rev == loader.view["screen_rev"], "stale click")
	click(Vector2(162,242))
	check(loader.view["feedback"] == "inst_b" and loader.last_event["expected_rev"] == rev and loader.last_event["item_id"] == "inst_b", "bound click")
	var row: Control = list.by_id["row_0"]
	var replay: AoiSpriteButton = row.get_node("replay") as AoiSpriteButton
	var old_replay: Callable = replay.action
	check(replay.size == Vector2(32,32) and replay.texture_click_mask.get_size() == Vector2i(64,64), "grid mask size")
	check(replay._has_point(Vector2(16,16)) and not replay._has_point(Vector2.ZERO), "grid alpha")
	check((replay.texture_hover as AtlasTexture).region == Rect2(64,0,64,64), "grid hover")
	check((replay.texture_pressed as AtlasTexture).region == Rect2(0,64,64,64), "grid press")
	var thumb: AoiSprite = row.get_child(0) as AoiSprite
	loader.request_thumbnail(thumb, "row_0", BlueprintData.dict(thumb.get_meta("media")))
	check(loader.pending > 0, "no pending page one thumbnail")
	loader.send("flip")
	old_replay.call()
	check(loader.audio.get_child_count() == 0 and loader.last_event["target"] == "flip", "stale replay")
	check(thumb.texture == null, "stale thumbnail painted")
	await settled()
	check(loader.dropped > 0 and thumb.get_meta("entry") == "thumb_b.agf", "thumbnail")
	check(thumb.texture.get_image().get_pixel(0,0).to_html(false) == "ecb57d", "wrong page pixels")
	var slider: AoiRangeSlider = loader.get_node("gain") as AoiRangeSlider
	var prior: String = bridge.observe_json()
	mouse(Vector2(120,530),true)
	check(bridge.observe_json() == prior, "drag preview escaped")
	mouse(Vector2(482,530),false)
	var after: Dictionary = loader.view["values"]
	check(after["volume"] == 100, "drag did not commit")
	click(Vector2(283,530))
	mouse(Vector2(120,530),true)
	check(slider.dragging and slider.preview != 50, "drag did not start")
	loader.send("open")
	check(not slider.dragging, "modal did not cancel")
	mouse(Vector2(410,530),false)
	var before: String = bridge.observe_json()
	click(Vector2(120,280))
	check(bridge.observe_json() == before and root.gui_get_hovered_control() is ColorRect, "modal input")
	var popup: AoiNineSlicePopup = loader.get_node("overlay/editor") as AoiNineSlicePopup
	popup.edit.text = "星图"
	click(Vector2(500,402))
	var values: Dictionary = loader.view["values"]
	check(values["commits"] == 1 and values["volume"] == 50 and values["note"] == "星图", "single commit")
	await settled()
	loader.free()
	bridge = null
	await process_frame
	if not failed:
		print("MOLD2 SAVED")
	quit(1 if failed else 0)

func verify_orbit() -> void:
	bridge = AoiBridge.new()
	var err: String = bridge.boot("orbit", tmp, tmp.path_join("profiles"), "", "", false)
	check(err.is_empty(), err)
	loader = BlueprintLoader.new()
	root.add_child(loader)
	loader.start(bridge)
	await settled()
	var receive: AoiSpriteButton = loader.get_node("receive") as AoiSpriteButton
	check(receive.texture_click_mask != null, "signal button mask")
	click(Vector2(73,165))
	check(loader.view["screen_id"] == "Lobby", "transparent corner")
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = Vector2(160,190)
	root.push_input(motion, true)
	check(receive.is_hovered(), "signal hover")
	click(Vector2(160,190))
	check(loader.view["screen_id"] == "Briefing", "mouse start")
	loader.send("tick", 4)
	var caption: AoiTextBox = loader.get_node("caption_box") as AoiTextBox
	check(caption.text.is_empty(), "early signal")
	await create_timer(0.02).timeout
	loader.send("tick", 1)
	check(caption.text.contains("Signal acquired") and BlueprintData.array(loader.view["values"]["history"]).size() == 1, "signal caption")
	check(loader.audio.is_channel_playing("voice"), "signal voice")
	var bus: AoiAudioBus = AoiAudioBus.new()
	root.add_child(bus)
	bus.apply_settings(bridge)
	var cue: Dictionary = {"channel": "voice:5", "source": "voice", "cue": "tone.wav"}
	for i: int in 5:
		bus.consume_commands(bridge, [cue])
	check(bus.get_child_count() == 5, "voice group overlap")
	var oldest: Node = bus.get_child(0)
	var second: Node = bus.get_child(1)
	bus.consume_commands(bridge, [cue])
	check(bus.get_child_count() == 5 and not is_instance_valid(oldest) and bus.get_child(0) == second, "voice group eviction")
	bus.stop_channel("voice")
	check(bus.get_child_count() == 0, "voice group stop")
	bus.free()
	loader.send("advance")
	loader.send("advance")
	await settled()
	receive = loader.get_node("receive") as AoiSpriteButton
	var key: InputEventKey = InputEventKey.new()
	key.keycode = OS.find_keycode_from_string(str(loader.view["values"]["receive_key"]))
	receive.shortcut = Shortcut.new()
	receive.shortcut.events = [key]
	key.pressed = true
	root.push_input(key, true)
	key.pressed = false
	root.push_input(key, true)
	await process_frame
	check(loader.view["screen_id"] == "Briefing", "receive shortcut")
	var safe: Dictionary = JSON.parse_string(bridge.set_streamer(true))
	loader.send("advance")
	caption = loader.get_node("caption_box") as AoiTextBox
	check(safe["policy_gen"] == 1, "signal generation")
	check(loader.view["values"]["caption"] == "[Hidden]", "signal policy")
	check(caption.text.contains("Hidden"), "private caption " + caption.text)
	check(not loader.audio.is_channel_playing("voice"), "private voice")
	await process_frame
	check(loader.audio.get_child_count() == 0, "voice cleanup")
	await settled()
	loader.free()
	bridge = null
	await process_frame

func verify_reload() -> void:
	var values: Dictionary = loader.view["values"]
	check(values["commits"] == 1 and values["note"] == "星图", "restore")
	var title: AoiTextBox = loader.get_node("heading") as AoiTextBox
	check(await title.ink_fits(), "CJK failed")
	var saved: String = title.text
	title.text = "[font_size=144]星图[/font_size]"
	check(not await title.ink_fits(), "overflow undetected")
	title.text = saved
	check(gate(), "reload gate")
	check(await CaptureDriver.capture(loader,out.path_join("studio-1x"),Vector2i(1280,720)), "1x capture")
	check(await CaptureDriver.capture(loader,out.path_join("studio-2x"),Vector2i(2560,1440)), "2x capture")
	check(gate(), "2x gate")
	loader.send("open")
	var popup: AoiNineSlicePopup = loader.get_node("overlay/editor") as AoiNineSlicePopup
	popup.edit.text = "Enter"
	var enter: InputEventKey = InputEventKey.new()
	enter.keycode = KEY_ENTER
	enter.pressed = true
	root.push_input(enter, true)
	enter.pressed = false
	root.push_input(enter, true)
	values = loader.view["values"]
	check(values["note"] == "Enter" and values["commits"] == 2, "Enter commit")
	var idle: String = bridge.observe_json()
	var step: Dictionary = JSON.parse_string(bridge.tick(0))
	check(idle == bridge.observe_json(), "zero tick")
	step = JSON.parse_string(bridge.tick(1))
	loader.render(BlueprintData.dict(step["view"]))
	var tracks: Dictionary = loader.view["tracks"]
	var frame: Dictionary = tracks["beacon"]
	check(idle != bridge.observe_json() and frame["entry"] == "pulse.agf", "tick")
	await process_frame
	var replay_point: Vector2 = Vector2(1206,259)
	click(replay_point)
	check(loader.last_event["target"] == "play" and loader.last_event["item_id"] == "row_1", "row replay")
	await settled()
	var voice: AudioStreamPlayer = loader.audio.get_child(0) as AudioStreamPlayer
	check(voice.playing and voice.stream is AudioStreamWAV and bridge.drain_audio_json() == "[]", "voice")
	var old: Dictionary = loader.token()
	var hd: Dictionary = bridge.load_sprite("art","card4.agf")
	check(hd["source_kind"] == "hd" and hd["tex_w"] == 816, "HD missing")
	var old_list: AoiScrollList = loader.get_node("records") as AoiScrollList
	var old_row: Control = old_list.by_id["row_0"]
	var old_thumb: AoiSprite = old_row.get_child(0) as AoiSprite
	check(old_thumb.texture != null and old_thumb.get_meta("source_kind") == "hd", "no active HD thumbnail")
	loader.request_thumbnail(old_thumb, "row_0", BlueprintData.dict(old_thumb.get_meta("media")))
	check(loader.pending > 0, "no pending HD thumbnail")
	var safe: Dictionary = JSON.parse_string(bridge.set_streamer(true))
	check(not is_instance_valid(old_thumb), "HD thumbnail retained")
	check(loader.generation == safe["policy_gen"], "policy not propagated")
	check(not voice.playing and voice.stream == null and bridge.load_audio("voice","tone.wav") == null and bridge.load_audio("se","tone.wav") == null, "mute")
	await process_frame
	click(replay_point)
	check(loader.last_event["policy_gen"] == loader.generation and loader.audio.get_child_count() == 0, "masked replay")
	var masked: Dictionary = bridge.load_sprite("art","card4.agf")
	check(masked["source_kind"] == "placeholder" and not masked.has("texture"), "HD fallback")
	check((loader.get_node("quad") as AoiSpriteButton).texture_normal == null, "old binding")
	old["target"] = "flip"
	old["expected_rev"] = loader.view["screen_rev"]
	var before: String = bridge.observe_json()
	var rejected: Dictionary = JSON.parse_string(bridge.dispatch_json(JSON.stringify(old)))
	var diag: Dictionary = rejected["diag"]
	check(not diag["accepted"] and bridge.observe_json() == before, "stale policy")
	await settled()
	var list: AoiScrollList = loader.get_node("records") as AoiScrollList
	var row: Control = list.by_id["row_0"]
	var thumb: AoiSprite = row.get_child(0) as AoiSprite
	check(thumb.get_meta("source_kind") == "streamer" and thumb.get_meta("policy_gen") == 1, "safe thumbnail")
	loader.free()
	bridge = null
	await process_frame
	await verify_orbit()
	# The Dummy mixer releases stopped playbacks asynchronously.
	await create_timer(0.15).timeout
	if not failed:
		print("MOLD2 PASS")
	quit(1 if failed else 0)
