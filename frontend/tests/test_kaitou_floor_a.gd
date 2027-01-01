extends SceneTree

## Headless or GL verification with a disposable profile. Arguments after -- are
## game_dir profile_dir tsv hd out_dir phase (1x, 2x_save or 2x_reload).

var bridge: AoiBridge
var loader: BlueprintLoader
var out_dir: String
var profile: String
var phase: String
var scale_factor: int
var failed: bool = false
var masked: bool = false
var pending_view: Dictionary = {}

func _initialize() -> void:
	call_deferred("_run")

func _expect(ok: Variant, message: String) -> void:
	var _accepted: bool = _check(ok, message)

func _check(ok: Variant, message: String) -> bool:
	if not BlueprintData.flag(ok) and not failed:
		failed = true
		push_error(phase + " failed: " + message)
	return BlueprintData.flag(ok)

# Skip drawing intermediate weekly dialogue without changing the rendered
# snapshot or bypassing action validation in the bridge.
func _snapshot() -> Dictionary:
	return loader.view if pending_view.is_empty() else pending_view

func _screen() -> String:
	return str(_snapshot()["screen_id"])

func _values() -> Dictionary:
	return _snapshot()["values"]

func _rows(key: String) -> Array:
	return BlueprintData.dict(_snapshot()["lists"]).get(key, [])

func _actions() -> Array:
	return _snapshot()["available_actions"]

func _send(target: String, item: String = "", value: Variant = null) -> void:
	if failed:
		return
	var event: Dictionary = loader.token(item)
	event["expected_rev"] = BlueprintData.integer(_snapshot()["screen_rev"])
	event["target"] = target
	event["value"] = value
	var step: Dictionary = JSON.parse_string(bridge.dispatch_json(JSON.stringify(event)))
	var diag: Dictionary = step["diag"]
	if _check(BlueprintData.flag(diag["accepted"]), "%s %s: %s" % [_screen(), target, diag["reason"]]):
		if not pending_view.is_empty():
			pending_view = step["view"]
			var _audio: String = bridge.drain_audio_json()
			return
		loader.render(BlueprintData.dict(step["view"]))
		loader.audio.consume(bridge)

func _run() -> void:
	await _exercise_profile()
	if loader:
		loader.audio.stop_all()
		loader.free()
	bridge = null
	# Dummy audio releases stopped playbacks asynchronously after mixing.
	await create_timer(0.15).timeout
	quit(1 if failed else 0)

func _exercise_profile() -> void:
	var args: PackedStringArray = OS.get_cmdline_user_args()
	if not _check(args.size() == 6, "Expected game_dir profile_dir tsv hd out_dir phase"):
		return
	phase = args[5]
	out_dir = args[4]
	profile = args[1].path_join("kaitou")
	scale_factor = 1 if phase.ends_with("1x") else 2
	if not _check(DirAccess.make_dir_recursive_absolute(out_dir) == OK, "Cannot create output directory"):
		return
	bridge = AoiBridge.new()
	if not FileAccess.file_exists(args[0].path_join("modern-aoi.toml")):
		var setup: Dictionary = JSON.parse_string(bridge.load_portable_setup_json(args[0]))
		if not _check(setup.get("detected_title") == "kaitou", "Portable title detection"):
			return
	var err: String = bridge.boot("kaitou", args[0], args[1], args[2] if scale_factor == 2 else "", args[3] if scale_factor == 2 else "", false)
	if not _check(err.is_empty(), err):
		return
	loader = BlueprintLoader.new()
	root.add_child(loader)
	loader.start(bridge)
	if _check(_screen() == "Logo", "Expected cold start at Logo"):
		_send("logo:skip")
		_expect(_screen() == "Title", "Logo skip failed")
		await _exercise()

func _capture(stem: String, screen: String) -> void:
	if failed or not _check(_screen() == screen, stem + " reached " + _screen()):
		return
	var path: String = out_dir.path_join("%s_%dx" % [stem, scale_factor])
	if not _check(await CaptureDriver.capture(loader, path, Vector2i(1280, 720) * scale_factor), "Capture " + stem):
		return
	if DisplayServer.get_name() == "headless":
		for suffix: String in ["geometry", "view", "blueprint", "ink", "player"]:
			var file: String = path + "." + suffix + ".json"
			if not _check(FileAccess.file_exists(file) and JSON.parse_string(FileAccess.get_file_as_string(file)) != null, "Missing or invalid " + file):
				return
	var issue: String = _gate()
	if not _check(issue.is_empty(), stem + ": " + issue):
		return
	var ink: Array = JSON.parse_string(FileAccess.get_file_as_string(path + ".ink.json"))
	for box: Dictionary in ink:
		if not _check(BlueprintData.flag(box["ink_fits"]), stem + " overflow " + str(box)):
			return
	print("CAPTURE ", stem, " ", scale_factor, "x")

func _streamer(stem: String) -> void:
	if scale_factor != 2 or failed:
		return
	var before: Dictionary = loader.view
	var screen: String = _screen()
	for on: bool in [true, false]:
		var generation: int = loader.generation
		var snapshot: Dictionary = JSON.parse_string(bridge.set_streamer(on))
		masked = on
		if not _check(loader.generation == generation + 1 and loader.view == snapshot and _screen() == screen, stem + " stale policy"):
			return
		if screen == "MessageWnd":
			var expected: String = "[Hidden]" if on else str(BlueprintData.dict(before["values"])["dialogue"])
			if not _check(_values()["dialogue"] == expected and not expected.is_empty(), stem + " dialogue"):
				return
			if on:
				var box: RichTextLabel = loader.find_child("dialogue", true, false) as RichTextLabel
				if not _check(box.get_parsed_text() == expected, "Unmasked rendered dialogue"):
					return
				for player: AudioStreamPlayer in loader.audio.get_children():
					if not _check(not player.playing or player.get_meta("channel") != "voice", "Voice still playing"):
						return
		var issue: String = _gate()
		if not _check(issue.is_empty(), stem + " policy: " + issue):
			return
		if on:
			await _capture(stem + "_streamer", screen)
		else:
			_expect(loader.view["tracks"] == before["tracks"] and loader.view["values"] == before["values"], stem + " did not restore")

func _exercise() -> void:
	if phase == "2x_reload":
		_send("open:load")
		_send("slot:select:2")
		_expect("FloorA_ColdNote_02" in str(_values().get("selected_slot_info")), "Saved note missing")
		_send("slot:commit")
		var saved: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(out_dir.path_join("opening_2x.view.json")))
		if _check(_screen() == "MessageWnd" and _values().get("line_id") == BlueprintData.dict(saved["values"])["line_id"], "Wrong restored line"):
			print("FLOOR_A_2X_RELOAD_PASS line=", _values()["line_id"])
		return
	if not _check(phase in ["1x", "2x_save"], "Unknown phase"):
		return
	_send("open:logo")
	# Frame zero is solid white. Sample the first cell of the second row.
	_expect(_values()["logo_frame"] == 0, "Logo did not start at frame zero")
	_send("tick", "", 12)
	_expect(_values()["logo_frame"] == 4, "Wrong logo frame")
	await _capture("logo", "Logo")
	_send("logo:skip")
	await _capture("title", "Title")
	if failed:
		return
	_expect(not (loader.get_node("btn_extra") as Control).visible and not _actions().has("open:extra"), "Locked extra visible or actionable")
	_expect(_rows("title_tiles").is_empty(), "Unexpected initial tiles")
	var prologue: AoiSpriteButton = loader.get_node("btn_prologue") as AoiSpriteButton
	prologue.mouse_entered.emit()
	_expect(_rows("title_tiles").size() == 143, "Missing tile grid")
	_expect(_gate().is_empty(), "Incorrect tile reveal")
	var start: Control = loader.get_node("btn_start") as Control
	start.position.x += 1
	var issue: String = _gate()
	start.position.x -= 1
	_expect("btn_start" in issue, "Missed one-pixel shift")
	var hits: int = 0
	for child: Node in loader.get_children():
		if child.get_meta("source_kind", "") == "hd":
			hits += 1
	_expect(scale_factor == 1 or hits > 0, "No HD title assets")
	_send("open:option")
	await _capture("option", "OptionWnd")
	_send("opt:vol:0:down")
	_expect(_values()["opt_vol_0"] == 7, "Incorrect volume step")
	_send("option:keyconfig")
	await _capture("keyconfig", "KeyConfig")
	_send("keyconfig:back")
	_send("back")
	_send("open:load")
	_expect(not FileAccess.file_exists(profile.path_join("slot_02.json")), "Use a fresh test profile")
	await _capture("saveload_empty", "SaveLoadWnd")
	_send("back")
	_send("open:manual")
	_expect(loader.view["modal"] == "confirm", "Missing confirmation")
	await _capture("popup_confirm", "Title")
	_send("modal:cancel")
	_send("route:prologue")
	_expect(not BlueprintData.flag(_values().get("save_allowed", true)), "Prologue allows saves")
	await _capture("message_prologue", "MessageWnd")
	var frame: Control = loader.find_child("frame", true, false) as Control
	var bar: Control = loader.find_child("namebar", true, false) as Control
	_expect(frame != null and is_equal_approx(frame.modulate.a, 0.625), "Default frame opacity")
	_expect(bar != null and bar.visible == (str(_values()["speaker"]) != ""), "Nameplate visibility")
	if failed:
		return
	if scale_factor == 2:
		var dialogue: AoiTextBox = loader.find_child("dialogue", true, false) as AoiTextBox
		if DisplayServer.get_name() == "headless":
			_expect(not dialogue.get_parsed_text().is_empty() and dialogue.get_content_width() <= dialogue.size.x and dialogue.get_content_height() <= dialogue.size.y, "Prologue layout overflow")
		else:
			_expect(await dialogue.ink_fits(), "Prologue ink overflow")
	await _streamer("message_prologue")
	_send("open:backlog")
	await _capture("backlog", "BackLogWnd")
	_expect(BlueprintData.dict(loader.view["tracks"]).has("bg") and BlueprintData.dict(loader.view["tracks"]).has("portrait_0"), "Backlog lost the stage")
	_send("back")
	_send("open:option")
	_send("open:title")
	_send("modal:confirm")
	_send("route:new_game")
	await _capture("calendar", "CalendarTransition")
	_expect(BlueprintData.dict(loader.view["tracks"]).has("bg"), "Calendar lost the background")
	_send("calendar:confirm")
	if not _check(BlueprintData.flag(_values().get("save_allowed", false)) and not str(_values().get("line_id", "")).is_empty(), "Missing saveable opening"):
		return
	await _capture("opening", "MessageWnd")
	_send("open:option")
	_send("open:save")
	_send("slot:select:2")
	_send("slot:commit")
	var popup: AoiNineSlicePopup = loader.find_child("popup_input", true, false) as AoiNineSlicePopup
	if not _check(loader.view["modal"] == "text_input" and popup != null and popup.edit != null, "Missing note editor"):
		return
	popup.edit.text = "FloorA_ColdNote_02"
	await _capture("popup_input", "SaveLoadWnd")
	popup.submit()
	_expect(loader.view["feedback"] == "saved:2", "Note submission failed")
	await _capture("saveload_filled", "SaveLoadWnd")
	if not failed:
		print("FLOOR_A_1X_PASS" if scale_factor == 1 else "FLOOR_A_2X_SAVE_PASS hd_hits=" + str(hits))

func _gate() -> String:
	var bounds: Rect2 = Rect2(Vector2.ZERO, Vector2(1280, 720))
	if loader.get_global_rect() != bounds:
		return "Wrong canvas"
	for child: Node in loader.find_children("*", "Control", true, false):
		var node: Control = child as Control
		if not node.is_visible_in_tree():
			continue
		if node.get_meta("policy_gen", loader.generation) != loader.generation:
			return "Stale generation " + str(node.get_path())
		if node is ColorRect and node.get_meta("kind", "") not in ["ModalDim", "StreamerPlaceholder"]:
			return "Unauthorized ColorRect " + str(node.get_path())
		if node is BaseButton or node is AoiRangeSlider or node is LineEdit or node is ScrollContainer or node.mouse_filter == Control.MOUSE_FILTER_PASS and node is RichTextLabel:
			var hit: Rect2 = node.get_global_rect()
			if not hit.has_area():
				return "Invalid hitbox " + str(node.get_path())
			var parent: Control = node.get_parent_control()
			while parent:
				if parent.clip_contents:
					hit = hit.intersection(parent.get_global_rect())
				parent = parent.get_parent_control()
			if hit.has_area() and not bounds.encloses(hit):
				return "Outside canvas %s %s" % [node.get_path(), hit]
	return _verify(loader, BlueprintData.array(loader.blueprint["nodes"]))

func _rect(r: Array) -> Rect2:
	return Rect2(BlueprintData.number(r[0]), BlueprintData.number(r[1]), BlueprintData.number(r[2]), BlueprintData.number(r[3]))

func _verify(parent: Control, specs: Array) -> String:
	for spec: Dictionary in specs:
		var id: String = spec["id"]
		var node: Control = parent.get_node_or_null(NodePath(id)) as Control
		var kind: String = spec["kind"]
		if not node or node.get_meta("kind", "") != kind or node.z_index != spec["z"]:
			return "Missing or incorrect " + id
		var expected: Rect2 = Rect2()
		var issue: String = ""
		if spec.has("rect"):
			expected = _rect(BlueprintData.array(spec["rect"]))
		match kind:
			"Variant":
				expected.size = loader.size
				var state: String = BlueprintData.dict(loader.view["variants"])[spec["state_key"]]
				issue = _verify(node, BlueprintData.array(BlueprintData.dict(spec["variants"]).get(state, [])))
			"Repeated", "ScrollList":
				if kind == "Repeated":
					expected.size = loader.size
				issue = _verify_items(node, spec)
			"ModalDim":
				expected.size = loader.size
			"TextBox":
				expected = expected.grow(-BlueprintData.number(spec["padding"]))
			"NineSlicePopup":
				var children: Array = BlueprintData.array(spec["buttons"]).duplicate()
				if spec["text_box"] != null:
					children.append(spec["text_box"])
				issue = _verify(node, children)
				if spec["input_box"] != null:
					var edit: LineEdit = (node as AoiNineSlicePopup).edit
					if not edit or edit.get_rect() != _rect(BlueprintData.array(BlueprintData.dict(spec["input_box"])["rect"])):
						return id + " input geometry"
			"DigitStrip":
				var value: Variant = _values().get(spec["value_key"], "")
				var digits: String = str(BlueprintData.integer(value)) if value is float or value is int else str(value)
				expected.size = Vector2(BlueprintData.number(spec["glyph_w"]) * digits.length(), BlueprintData.number(spec["glyph_h"]))
			"RangeSlider":
				expected.size = AoiSprite.logical(loader.load_media(BlueprintData.dict(spec["track_media"]))).max(AoiSprite.logical(loader.load_media(BlueprintData.dict(spec["thumb_media"]))))
		if not issue.is_empty():
			return issue
		var data: Dictionary = {}
		if kind in ["Sprite", "SpriteButton", "TimelineTrack"]:
			var media: Variant = spec.get("media_id")
			if kind == "TimelineTrack":
				media = BlueprintData.dict(loader.view["tracks"]).get(spec["track_key"])
			elif BlueprintData.flag(spec.get("use_item_media", false)):
				media = BlueprintData.dict(parent.get_meta("item_entry"))["thumbnail"]
			if media == null:
				if node.visible:
					return id + " inactive media visible"
				continue
			var source: Dictionary = media
			data = loader.load_media(source)
			var entry: Dictionary = parent.get_meta("item_entry", {})
			var crop: Variant = BlueprintLoader.resolve_crop(spec.get("crop", "Full"), _values(), entry)
			if kind == "Sprite" and not BlueprintData.flag(entry.get("enabled", true)) and node.visible:
				return id + " disabled item visible"
			expected.size = AoiSprite.logical(data) / Vector2(AoiSprite.cells(crop))
			if spec["id"] == "tile":
				var tile_index: int = str(entry["template_id"]).to_int()
				var origin: Vector2 = Vector2(tile_index % 13 * 73 - 17, floori(tile_index / 13.0) * 73 - 34)
				var tile: Rect2 = Rect2(origin, Vector2(73, 73)).intersection(Rect2(0, 0, 932, 720))
				if parent.position != tile.position:
					return id + " wrong tile position"
				expected.size = tile.size
			var texture: Texture2D = (node as AoiSpriteButton).texture_normal if node is AoiSpriteButton else (node as AoiSprite).texture
			var atlas: AtlasTexture = texture as AtlasTexture
			if masked and source["archive"] in ["ev", "std", "kao", "sam"] and data["source_kind"] not in ["placeholder", "streamer"]:
				return id + " exposed sensitive media"
			if node.get_meta("source_kind") != data["source_kind"] or data["policy_gen"] != loader.generation:
				return id + " stale source"
			if data.has("texture"):
				if not atlas or atlas.atlas != data["texture"]:
					return id + " stale texture"
				if spec["id"] == "tile" and entry.has("template_id"):
					var factor: Vector2 = atlas.atlas.get_size() / Vector2(932, 720)
					if node.visible != BlueprintData.flag(entry["enabled"]) or atlas.region != Rect2(parent.position * factor, expected.size * factor):
						return id + " wrong tile cell"
			elif texture != null or (node is AoiSprite and not node.has_node("__placeholder")):
				return id + " missing mask"
		if spec.has("placement"):
			var rule: Dictionary = spec["placement"]
			match rule["rule"]:
				"TrackPos":
					var xy: Variant = _values().get(rule["key"])
					if xy is Array and BlueprintData.array(xy).size() == 2:
						expected.position = Vector2(BlueprintData.number(xy[0]), BlueprintData.number(xy[1]))
					else:
						expected.position = Vector2(BlueprintData.number(rule["fallback_x"]), BlueprintData.number(rule["fallback_y"]))
						if expected.position == Vector2.ZERO:
							expected.position = Vector2(BlueprintData.number(data.get("ox", data.get("origin_x", 0))), BlueprintData.number(data.get("oy", data.get("origin_y", 0))))
				"AgfOrigin":
					expected.position = Vector2(BlueprintData.number(data["origin_x"]), BlueprintData.number(data["origin_y"]))
				"AnchorOffset":
					expected.position = parent.size * Vector2(BlueprintData.number(rule["anchor_x"]), BlueprintData.number(rule["anchor_y"])) + Vector2(BlueprintData.number(rule["dx"]), BlueprintData.number(rule["dy"]))
				"ExplicitPos", "NineSliceMargins":
					expected.position = Vector2(BlueprintData.number(rule["x"]), BlueprintData.number(rule["y"]))
					if rule.has("w"):
						expected.size = Vector2(BlueprintData.number(rule["w"]), BlueprintData.number(rule["h"]))
		if node.get_rect() != expected:
			return "%s expected %s got %s" % [node.get_path(), expected, node.get_rect()]
	return ""

func _verify_items(group: Control, spec: Dictionary) -> String:
	var items: Array = _rows(str(spec["list_key"]))
	var scroll: AoiScrollList = group as AoiScrollList
	var units: Dictionary = scroll.by_id if scroll else group.get_meta("instances")
	if units.size() != items.size():
		return "Item count " + str(group.get_path())
	for i: int in items.size():
		var item: Dictionary = items[i]
		var unit: Control = units.get(item["instance_id"])
		var pos: Vector2 = Vector2.ZERO
		if scroll:
			pos.y = i * BlueprintData.number(spec["row_height"])
		else:
			var layout: Dictionary = spec["layout"]
			if layout.has("Grid"):
				var g: Dictionary = layout["Grid"]
				var cols: int = BlueprintData.integer(g["cols"])
				pos = Vector2(BlueprintData.number(g["origin_x"]) + i % cols * BlueprintData.number(g["cell_w"]), BlueprintData.number(g["origin_y"]) + floori(float(i) / cols) * BlueprintData.number(g["cell_h"]))
			else:
				var points: Array = layout["ExplicitItems"]
				if i < points.size() or points.size() == 1:
					var point: Array = points[i % points.size()]
					pos = Vector2(BlueprintData.number(point[0]), BlueprintData.number(point[1]))
		if not unit or unit.position != pos:
			return "Item geometry " + str(item["instance_id"])
		var issue: String = _verify(unit, BlueprintData.array(spec["item_template"]))
		if not issue.is_empty():
			return issue
	return ""
