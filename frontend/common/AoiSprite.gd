class_name AoiSprite
extends TextureRect

static func cells(crop: Variant) -> Vector2i:
	if crop is Dictionary:
		var spec: Dictionary = crop
		if spec.has("Grid"):
			var grid: Dictionary = spec["Grid"]
			return Vector2i(BlueprintData.integer(grid["cols"]), BlueprintData.integer(grid["rows"]))
		return Vector2i(BlueprintData.integer(spec.get("HorizontalStates", 1)), BlueprintData.integer(spec.get("VerticalStates", 1)))
	return Vector2i.ONE

static func atlas(data: Dictionary, grid: Vector2i, index: int) -> AtlasTexture:
	var part: AtlasTexture = AtlasTexture.new()
	part.atlas = data["texture"]
	var tex_size: Vector2 = part.atlas.get_size()
	var lw: float = BlueprintData.number(data["logical_w"])
	var lh: float = BlueprintData.number(data["logical_h"])
	var cell: Vector2 = tex_size / Vector2(grid)
	if lw > 0.0 and lh > 0.0:
		cell = logical(data) * (tex_size / Vector2(lw, lh)) / Vector2(grid)
	part.region = Rect2(Vector2(index % grid.x, floori(float(index) / grid.x)) * cell, cell)
	part.filter_clip = true
	return part

static func logical(data: Dictionary) -> Vector2:
	var lw: float = BlueprintData.number(data["logical_w"])
	var lh: float = BlueprintData.number(data["logical_h"])
	var fw: float = BlueprintData.number(data.get("frame_w", 0))
	var fh: float = BlueprintData.number(data.get("frame_h", 0))
	return Vector2(fw if (fw > 0.0 and fw <= lw) else lw, fh if (fh > 0.0 and fh <= lh) else lh)

static func place(node: Control, rule: Dictionary, data: Dictionary = {}, values: Dictionary = {}) -> void:
	match rule["rule"]:
		"TrackPos":
			var point: Variant = values.get(rule["key"])
			if point is Array and BlueprintData.array(point).size() == 2:
				node.position = Vector2(BlueprintData.number(point[0]), BlueprintData.number(point[1]))
			else:
				var fallback: Vector2 = Vector2(BlueprintData.number(rule["fallback_x"]), BlueprintData.number(rule["fallback_y"]))
				if fallback == Vector2.ZERO and (data.has("ox") or data.has("origin_x")):
					fallback = Vector2(BlueprintData.number(data.get("ox", data.get("origin_x", 0))), BlueprintData.number(data.get("oy", data.get("origin_y", 0))))
				node.position = fallback
		"AgfOrigin":
			node.position = Vector2(BlueprintData.number(data["origin_x"]), BlueprintData.number(data["origin_y"]))
		"AnchorOffset":
			var anchor: Vector2 = Vector2(BlueprintData.number(rule["anchor_x"]), BlueprintData.number(rule["anchor_y"]))
			node.position = node.get_parent_control().size * anchor + Vector2(BlueprintData.number(rule["dx"]), BlueprintData.number(rule["dy"]))
		"ExplicitPos", "NineSliceMargins":
			node.position = Vector2(BlueprintData.number(rule["x"]), BlueprintData.number(rule["y"]))
			if rule.has("w"):
				node.size = Vector2(BlueprintData.number(rule["w"]), BlueprintData.number(rule["h"]))

func bind_sprite(data: Dictionary, crop: Variant) -> void:
	expand_mode = EXPAND_IGNORE_SIZE
	mouse_filter = MOUSE_FILTER_IGNORE
	var grid: Vector2i = cells(crop)
	size = logical(data) / Vector2(grid)
	var ph: ColorRect = get_node_or_null("__placeholder") as ColorRect
	if data.has("texture"):
		var part: AtlasTexture = atlas(data, grid, 0)
		if crop is Dictionary and BlueprintData.dict(crop).has("region"):
			var region: Rect2 = crop["region"]
			var factor: Vector2 = part.region.size / size
			part.region = Rect2(region.position * factor, region.size * factor)
			size = region.size
		texture = part
		if ph != null:
			ph.free()
	else:
		texture = null
		if str(data.get("source_kind", "")) == "placeholder":
			if ph == null:
				ph = ColorRect.new()
				ph.name = "__placeholder"
				ph.set_meta("kind", "StreamerPlaceholder")
				ph.mouse_filter = MOUSE_FILTER_IGNORE
				ph.color = Color(0.14, 0.16, 0.22, 1.0)
				add_child(ph)
			ph.size = size
			ph.set_meta("policy_gen", data.get("policy_gen", 0))
	set_meta("source_kind", data["source_kind"])
