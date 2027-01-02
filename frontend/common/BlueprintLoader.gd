class_name BlueprintLoader
extends Control

signal rendered

var bridge: AoiBridge
var view: Dictionary = {}
var audio: AoiAudioBus = AoiAudioBus.new()
var pending: int = 0
var dropped: int = 0
var last_event: Dictionary = {}
var blueprint: Dictionary
var generation: int = -1
var dim_z: int = RenderingServer.CANVAS_ITEM_Z_MIN

var last_dispatch_ms: float = 0.0
var last_render_ms: float = 0.0
var last_audio_ms: float = 0.0
var render_count: int = 0

func profiler_summary() -> Dictionary:
	var stats: Dictionary = JSON.parse_string(bridge.profiler_json()) if bridge != null else {}
	stats.merge({
		"fps": Engine.get_frames_per_second(),
		"screen_id": view.get("screen_id", ""),
		"screen_rev": view.get("screen_rev", 0),
		"last_dispatch_ms": last_dispatch_ms,
		"last_render_ms": last_render_ms,
		"last_audio_ms": last_audio_ms,
		"render_count": render_count,
	})
	return stats

func _exit_tree() -> void:
	AoiSpriteButton.clear_mask_cache()
	if bridge != null:
		bridge.clear_caches()

func _init() -> void:
	mouse_filter = MOUSE_FILTER_IGNORE

func start(api: AoiBridge) -> void:
	mouse_filter = MOUSE_FILTER_IGNORE
	clip_contents = true
	if bridge:
		bridge.policy_changed.disconnect(policy_changed)
		generation = -1
	else:
		add_child(audio)
	bridge = api
	if bridge.policy_changed.connect(policy_changed) != OK:
		push_error("Policy connection failed")
	audio.apply_settings(bridge)
	render(BlueprintData.dict(JSON.parse_string(bridge.observe_json())))
	audio.consume(bridge)

func token(item: String = "") -> Dictionary:
	return {"expected_rev":BlueprintData.integer(view["screen_rev"]), "policy_gen":generation, "item_id":null if item.is_empty() else item}

func send(target: String, value: Variant = null) -> void:
	dispatch(value, target, token())

func dispatch(value: Variant, target: String, stamp: Dictionary) -> void:
	if stamp["expected_rev"] != view["screen_rev"] or stamp["policy_gen"] != generation:
		return
	var started: int = Time.get_ticks_usec()
	last_event = stamp.duplicate()
	last_event["target"] = target
	last_event["value"] = value
	var step: Dictionary = JSON.parse_string(bridge.dispatch_json(JSON.stringify(last_event)))
	last_dispatch_ms = (Time.get_ticks_usec() - started) / 1000.0
	var diag: Dictionary = step["diag"]
	if diag["accepted"]:
		render(BlueprintData.dict(step["view"]))
		started = Time.get_ticks_usec()
		audio.apply_settings(bridge)
		audio.consume(bridge)
		last_audio_ms = (Time.get_ticks_usec() - started) / 1000.0
	else:
		for child: Node in find_children("*", "Control", true, false):
			if child is AoiNineSlicePopup:
				(child as AoiNineSlicePopup).reset_submit()

func apply_update(response: String) -> String:
	var update: Dictionary = JSON.parse_string(response)
	if not update["ok"]:
		return update["error"]
	render(BlueprintData.dict(update["view"]))
	return ""

func policy_changed(snapshot: String) -> void:
	render(BlueprintData.dict(JSON.parse_string(snapshot)))

func apply_track(sprite: AoiSprite, key: String, data: Dictionary, values: Dictionary) -> void:
	if values.has("track_order:" + key):
		sprite.z_index += BlueprintData.integer(values["track_order:" + key])
	var grid: Variant = values.get("track_grid:" + key)
	if grid is Array and BlueprintData.array(grid).size() >= 3:
		var cells: Vector2i = Vector2i(BlueprintData.integer(grid[0]), BlueprintData.integer(grid[1]))
		if cells.x > 0 and cells.y > 0:
			sprite.size = AoiSprite.logical(data) / Vector2(cells)
			if data.has("texture"):
				sprite.texture = AoiSprite.atlas(data, cells, BlueprintData.integer(grid[2]))
	var offset: Variant = values.get("track_offset:" + key)
	if offset is Array and BlueprintData.array(offset).size() >= 2:
		sprite.position += Vector2(BlueprintData.number(offset[0]), BlueprintData.number(offset[1]))
	var zoom: Variant = values.get("track_scale:" + key)
	if zoom is Array and BlueprintData.array(zoom).size() >= 2:
		sprite.scale = Vector2(BlueprintData.number(zoom[0]), BlueprintData.number(zoom[1]))
	elif zoom is float or zoom is int:
		sprite.scale = Vector2.ONE * BlueprintData.number(zoom)
	else:
		sprite.scale = Vector2.ONE
	var tint: Variant = values.get("track_color:" + key)
	if tint is Array and BlueprintData.array(tint).size() >= 4:
		sprite.modulate *= Color(BlueprintData.number(tint[0]), BlueprintData.number(tint[1]), BlueprintData.number(tint[2]), BlueprintData.number(tint[3]))

func render(snapshot: Dictionary) -> void:
	var started: int = Time.get_ticks_usec()
	var changed: bool = generation != BlueprintData.integer(snapshot["policy_gen"])
	var new_screen: bool = view.get("screen_id") != snapshot["screen_id"]
	view = snapshot
	if changed:
		AoiSpriteButton.clear_mask_cache()
	if changed or new_screen:
		generation = BlueprintData.integer(view["policy_gen"])
		audio.invalidate(bridge)
		for n: Node in get_children():
			if n != audio:
				remove_child(n)
				if changed:
					n.free()
				else:
					n.queue_free()
		blueprint = JSON.parse_string(bridge.blueprint_json(str(view["screen_id"])))
		var canvas: Array = blueprint["canvas"]
		size = Vector2(BlueprintData.number(canvas[0]), BlueprintData.number(canvas[1]))
	if view["modal"] != null:
		for node: Node in find_children("*", "Control", true, false):
			if node is AoiRangeSlider:
				(node as AoiRangeSlider).cancel()
	var nodes: Array = blueprint["nodes"]
	dim_z = _active_dim_z(nodes, 0)
	reconcile(self, nodes, "")
	var roles: Dictionary = BlueprintData.dict(blueprint.get("roles", {}))
	var values: Dictionary = view["values"]
	for node_id: String in BlueprintData.array(roles.get("alpha_nodes", [])):
		var backing: CanvasItem = find_child(node_id, true, false) as CanvasItem
		if backing != null:
			backing.modulate.a = clampf(BlueprintData.number(values.get("window_alpha_opacity", 1.0)), 0.15, 1.0)
	render_count += 1
	rendered.emit()
	last_render_ms = (Time.get_ticks_usec() - started) / 1000.0

func load_media(media: Dictionary) -> Dictionary:
	return bridge.load_sprite(str(media["archive"]), str(media["entry"]))

func request_thumbnail(thumb: AoiSprite, key: String, media: Dictionary) -> void:
	var stamp: Dictionary = token(key)
	pending += 1
	var data: Dictionary = bridge.poll_thumbnail(str(media["archive"]), str(media["entry"]))
	while true:
		await get_tree().process_frame
		if not is_instance_valid(thumb) or stamp != token(str(thumb.get_meta("item_id"))):
			pending -= 1
			dropped += 1
			return
		if not data.is_empty():
			break
		data = bridge.poll_thumbnail(str(media["archive"]), str(media["entry"]))
	pending -= 1
	if data.has("error") or data["policy_gen"] != generation:
		dropped += 1
		return
	thumb.bind_sprite(data, "Full")
	thumb.set_meta("media", media)
	thumb.set_meta("entry", media["entry"])
	thumb.set_meta("policy_gen", generation)

func create(kind: String) -> Control:
	match kind:
		"Sprite", "TimelineTrack": return AoiSprite.new()
		"SpriteButton": return AoiSpriteButton.new()
		"ScrollList": return AoiScrollList.new()
		"TextBox": return AoiTextBox.new()
		"RangeSlider": return AoiRangeSlider.new()
		"DigitStrip": return AoiDigitStrip.new()
		"NineSlicePopup": return AoiNineSlicePopup.new()
		"ModalDim", "StreamerPlaceholder": return ColorRect.new()
		"Repeated", "Variant":
			var group: Control = Control.new()
			group.mouse_filter = MOUSE_FILTER_IGNORE
			group.size = size
			return group
	push_error("Unknown blueprint primitive " + kind)
	return null

func _visible(spec: Dictionary) -> bool:
	return spec.get("visible_when") == null or BlueprintData.flag(BlueprintData.dict(view["values"]).get(spec["visible_when"], false))

func _variant_children(spec: Dictionary) -> Array:
	var choices: Dictionary = spec["variants"]
	var key: String = spec["state_key"]
	var fallback: String = ""
	if key == "modal_kind":
		fallback = str(view["modal"]) if view["modal"] != null else "none"
	var state: String = str(BlueprintData.dict(view["variants"]).get(key, fallback))
	return BlueprintData.array(choices.get(state, []))

func _active_dim_z(nodes: Array, base_z: int) -> int:
	var highest: int = RenderingServer.CANVAS_ITEM_Z_MIN
	for spec: Dictionary in nodes:
		if not _visible(spec):
			continue
		var z: int = base_z + BlueprintData.integer(spec.get("z", 0))
		var children: Array
		match spec["kind"]:
			"ModalDim":
				highest = maxi(highest, z)
				continue
			"Variant":
				children = _variant_children(spec)
			"Repeated", "ScrollList":
				if BlueprintData.array(BlueprintData.dict(view["lists"])[spec["list_key"]]).is_empty():
					continue
				children = spec["item_template"]
			"NineSlicePopup":
				children = spec["buttons"]
			_:
				continue
		highest = maxi(highest, _active_dim_z(children, z))
	return highest

func behind_dim(node: Control) -> bool:
	var z: int = 0
	while node != self and node != null:
		z += node.z_index
		if not node.z_as_relative:
			break
		node = node.get_parent_control()
	return z < dim_z

func reconcile(parent: Control, nodes: Array, item: String) -> void:
	var keep: Dictionary = {}
	for spec: Dictionary in nodes:
		var id: String = spec["id"]
		var kind: String = spec["kind"]
		var node: Control = parent.get_node_or_null(NodePath(id)) as Control
		if node and node.get_meta("kind") != kind:
			parent.remove_child(node)
			node.queue_free()
			node = null
		var fresh: bool = node == null
		if fresh:
			node = create(kind)
			node.name = id
			node.set_meta("kind", kind)
			parent.add_child(node)
		if not item.is_empty() and parent.has_meta("item_entry"):
			node.set_meta("item_entry", parent.get_meta("item_entry"))
		keep[id] = true
		node.z_index = BlueprintData.integer(spec.get("z", 0))
		node.set_meta("policy_gen", generation)
		node.set_meta("item_id", item)
		if spec.has("rect"):
			var rect: Array = spec["rect"]
			node.position = Vector2(BlueprintData.number(rect[0]), BlueprintData.number(rect[1]))
			node.size = Vector2(BlueprintData.number(rect[2]), BlueprintData.number(rect[3]))
		bind_node(node, spec, item, fresh)
	for child: Node in parent.get_children():
		if child.has_meta("kind") and not keep.has(str(child.name)):
			parent.remove_child(child)
			child.queue_free()

# Resolve projection-dependent frames before comparing a button's cached crop.
static func resolve_crop(crop: Variant, values: Dictionary, item_entry: Variant = null) -> Variant:
	if not crop is Dictionary:
		return crop
	var spec: Dictionary = crop
	if spec.has("ItemRegions"):
		var regions: Array = spec["ItemRegions"]
		var region: Array = regions[str(item_entry["template_id"]).to_int()]
		return {"region": Rect2(BlueprintData.number(region[0]), BlueprintData.number(region[1]), BlueprintData.number(region[2]), BlueprintData.number(region[3]))}
	if spec.has("Cell"):
		var cell: Dictionary = spec["Cell"]
		var index: int
		if cell["index_key"] == "$item_cell" and item_entry is Dictionary:
			var entry: Dictionary = item_entry
			var cell_id: String = str(entry.get("template_id", ""))
			if not cell_id.is_valid_int():
				cell_id = str(entry["instance_id"]).rsplit("_", true, 1)[-1]
			index = cell_id.to_int()
		else:
			index = BlueprintData.integer(values[cell["index_key"]])
		return {"Grid": {"cols": cell["cols"], "rows": cell["rows"]}, "index": index}
	if spec.has("ButtonStates"):
		var states: Dictionary = spec["ButtonStates"]
		var frames: Dictionary = states["cells"]
		if states.get("active") is Dictionary:
			var active: Dictionary = states["active"]
			if BlueprintData.flag(values[active["value_key"]]):
				frames = active["cells"]
		return {"Grid": {"cols": states["cols"], "rows": states["rows"]}, "frames": frames}
	return crop

func bind_node(node: Control, spec: Dictionary, item: String, fresh: bool) -> void:
	var values: Dictionary = view["values"]
	var lists: Dictionary = view["lists"]
	var tracks: Dictionary = view["tracks"]
	var kind: String = spec["kind"]
	var stamp: Dictionary = token(item)
	node.visible = _visible(spec)
	match kind:
		"Sprite", "SpriteButton", "TimelineTrack":
			if kind == "TimelineTrack" and not tracks.has(spec["track_key"]):
				node.visible = false
				return
			var media: Dictionary = tracks[spec["track_key"]] if kind == "TimelineTrack" else spec["media_id"]
			var item_entry: Dictionary = node.get_meta("item_entry", {})
			if BlueprintData.flag(spec.get("use_item_media", false)):
				if not item_entry.get("thumbnail") is Dictionary:
					node.visible = false
					return
				media = BlueprintData.dict(item_entry["thumbnail"])
			var data: Dictionary = load_media(media)
			var crop: Variant = resolve_crop(spec.get("crop", "Full"), values, item_entry)
			if node is AoiSpriteButton:
				var button: AoiSpriteButton = node as AoiSpriteButton
				button.bind_button(data, crop, BlueprintData.flag(spec["alpha_mask"]))
				var avail: Array = BlueprintData.array(view.get("available_actions", []))
				button.disabled = button.texture_normal == null or not avail.has(spec["action_target"])
				button.action = dispatch.bind(null, spec["action_target"], stamp)
				button.hover_action = dispatch.bind(null, spec["hover_target"], stamp) if spec.get("hover_target") is String and avail.has(spec["hover_target"]) else Callable()
				if not item.is_empty():
					var item_enabled: bool = BlueprintData.flag(item_entry.get("enabled", true))
					button.disabled = button.disabled or not item_enabled
					var selected: bool = item == values.get("selected_item", "") or BlueprintData.flag(item_entry.get("selected", false))
					button.set_meta("selected", selected)
					button.self_modulate = Color.WHITE if selected or values.get("selected_item", "") == "" else Color(0.72,0.76,0.84)
				button.self_modulate.a = 0.0 if BlueprintData.flag(spec.get("hit_only", false)) else 1.0
				var popup: AoiNineSlicePopup = node.get_parent() as AoiNineSlicePopup
				if popup and popup.edit and popup.get_meta("target") == spec["action_target"]:
					button.action = popup.submit
			else:
				var sprite: AoiSprite = node as AoiSprite
				sprite.bind_sprite(data, crop)
				if crop is Dictionary and BlueprintData.dict(crop).has("index") and data.has("texture"):
					sprite.texture = AoiSprite.atlas(data, AoiSprite.cells(crop), BlueprintData.integer(crop["index"]))
				if kind == "Sprite" and not BlueprintData.flag(item_entry.get("enabled", true)):
					node.visible = false
			var tint_key: String = item if not item.is_empty() else str(spec["id"])
			node.modulate = Color(1.0, 0.95, 0.38) if BlueprintData.flag(values.get("tint:" + tint_key, false)) else Color.WHITE
			# The modal already shades its inactive backdrop.
			if node is AoiSpriteButton and (node as AoiSpriteButton).disabled and not behind_dim(node):
				(node as AoiSpriteButton).update_disabled_tint()
			AoiSprite.place(node, BlueprintData.dict(spec["placement"]), data, values)
			if kind == "TimelineTrack":
				apply_track(node as AoiSprite, str(spec["track_key"]), data, values)
		"Repeated":
			repeat_items(node, spec, BlueprintData.array(lists[spec["list_key"]]))
		"Variant":
			reconcile(node, _variant_children(spec), item)
		"ScrollList":
			var scroll: AoiScrollList = node as AoiScrollList
			scroll.populate(BlueprintData.array(lists[spec["list_key"]]), BlueprintData.integer(spec["row_height"]), request_thumbnail)
			var template: Array = spec["item_template"]
			for key: String in scroll.by_id:
				reconcile(scroll.by_id[key], template, key)
		"RangeSlider":
			var slider: AoiRangeSlider = node as AoiRangeSlider
			var rail: Dictionary = load_media(BlueprintData.dict(spec["track_media"]))
			slider.bind_range(spec, rail, load_media(BlueprintData.dict(spec["thumb_media"])), BlueprintData.number(values[spec["value_key"]]))
			slider.commit = dispatch.bind(spec["commit_target"], stamp)
			AoiSprite.place(node, BlueprintData.dict(spec["placement"]), rail)
		"DigitStrip":
			var strip: Dictionary = load_media(BlueprintData.dict(spec["media_id"]))
			var raw_val: Variant = values.get(spec["value_key"], "")
			var str_val: String = str(BlueprintData.integer(raw_val)) if (raw_val is int or raw_val is float) else str(raw_val)
			(node as AoiDigitStrip).bind_digits(strip, spec, str_val)
			AoiSprite.place(node, BlueprintData.dict(spec["placement"]), strip)
		"TextBox":
			var content: String = str(values.get(spec["text_key"], ""))
			if spec["text_key"] == "$item_label":
				var entry: Variant = node.get_parent().get_meta("item_entry", null)
				content = str(entry["label"]) if entry is Dictionary else ""
			var spans: Array = JSON.parse_string(bridge.spans_json(content))
			(node as AoiTextBox).bind_text(spec, spans, BlueprintData.dict(values.get("palette", {})))
		"ModalDim":
			var c: Array = spec["color_rgba"]
			(node as ColorRect).color = Color(BlueprintData.number(c[0]),BlueprintData.number(c[1]),BlueprintData.number(c[2]),BlueprintData.number(c[3]))
			node.mouse_filter = MOUSE_FILTER_STOP
			node.size = size
		"StreamerPlaceholder":
			if fresh:
				var label: Label = Label.new()
				label.text = spec["label"]
				node.add_child(label)
		"NineSlicePopup":
			var popup: AoiNineSlicePopup = node as AoiNineSlicePopup
			if fresh:
				var pieces: Array[Dictionary] = []
				for piece: Dictionary in spec["pieces"]:
					pieces.append(load_media(piece))
				popup.bind_popup(spec, pieces, values)
			if spec["input_box"] != null:
				var box: Dictionary = spec["input_box"]
				popup.set_meta("target", box["commit_target"])
				popup.confirm = dispatch.bind(box["commit_target"], stamp)
			var children: Array = BlueprintData.array(spec["buttons"]).duplicate()
			if spec["text_box"] != null:
				children.append(spec["text_box"])
			reconcile(node, children, item)

func repeat_items(group: Control, spec: Dictionary, items: Array) -> void:
	var old: Dictionary = group.get_meta("instances", {})
	var next: Dictionary = {}
	for i: int in items.size():
		var entry: Dictionary = items[i]
		var key: String = entry["instance_id"]
		var unit: Control = old.get(key)
		if unit == null:
			unit = Control.new()
			unit.mouse_filter = MOUSE_FILTER_IGNORE
			unit.set_meta("instance_id", key)
			group.add_child(unit)
		next[key] = unit
		unit.set_meta("item_entry", entry)
		group.move_child(unit, i)
		var layout: Dictionary = spec["layout"]
		if layout.has("Grid"):
			var grid: Dictionary = layout["Grid"]
			var cols: int = BlueprintData.integer(grid["cols"])
			unit.position = Vector2(BlueprintData.integer(grid["origin_x"]) + (i % cols) * BlueprintData.integer(grid["cell_w"]), BlueprintData.integer(grid["origin_y"]) + floori(float(i) / cols) * BlueprintData.integer(grid["cell_h"]))
		else:
			var positions: Array = layout["ExplicitItems"]
			if i < positions.size():
				var point: Array = positions[i]
				unit.position = Vector2(BlueprintData.number(point[0]), BlueprintData.number(point[1]))
			elif positions.size() == 1:
				var point0: Array = positions[0]
				unit.position = Vector2(BlueprintData.number(point0[0]), BlueprintData.number(point0[1]))
			else:
				unit.position = Vector2.ZERO
		reconcile(unit, BlueprintData.array(spec["item_template"]), key)
	for key: String in old:
		if not next.has(key):
			var dead: Control = old[key]
			group.remove_child(dead)
			dead.queue_free()
	group.set_meta("instances", next)

func dump_visible_geometry_json() -> String:
	var records: Array[Dictionary] = []
	for child: Node in find_children("*", "Control", true, false):
		var node: Control = child as Control
		var kind: String = node.get_meta("kind", node.get_class())
		var rect: Rect2 = node.get_global_rect()
		var visible: bool = node.is_visible_in_tree()
		var parent: Control = node.get_parent_control()
		var clipped: Rect2 = rect
		while parent:
			if parent.clip_contents:
				clipped = clipped.intersection(parent.get_global_rect())
				visible = visible and clipped.has_area()
			parent = parent.get_parent_control()
		records.append({
			"path":str(get_path_to(node)), "item_id":node.get_meta("item_id",""),
			"rect":[rect.position.x,rect.position.y,rect.size.x,rect.size.y],
			"z_index":node.z_index, "visible":visible,
			"source_kind":node.get_meta("source_kind",""),
			"policy_gen":node.get_meta("policy_gen",generation), "node_type":kind,
			"unauthorized":node is ColorRect and kind not in ["ModalDim","StreamerPlaceholder"]
		})
	return JSON.stringify(records)
