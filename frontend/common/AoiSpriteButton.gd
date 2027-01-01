class_name AoiSpriteButton
extends TextureButton

static var mask_cache: Dictionary = {}

static func clear_mask_cache() -> void:
	mask_cache.clear()

var action: Callable
var hover_action: Callable
var held_action: Callable
var bound_texture: Texture2D

func _ready() -> void:
	ignore_texture_size = true
	stretch_mode = STRETCH_SCALE
	focus_mode = FOCUS_ALL
	if mouse_entered.connect(_hover) != OK:
		push_error("Signal connection failed")
	if button_down.connect(_hold) != OK:
		push_error("Signal connection failed")
	if pressed.connect(_commit) != OK:
		push_error("Signal connection failed")

func _hover() -> void:
	if hover_action.is_valid():
		hover_action.call()

func update_disabled_tint() -> void:
	modulate = Color(0.45, 0.48, 0.54, 0.72) if disabled and texture_disabled == null else Color.WHITE

func _hold() -> void:
	held_action = action

func _commit() -> void:
	var send: Callable = held_action if held_action.is_valid() else action
	held_action = Callable()
	send.call()

func bind_button(data: Dictionary, crop: Variant, mask: bool) -> void:
	var current: Texture2D = data.get("texture")
	if current != null and bound_texture == current and get_meta("crop", "") == crop and get_meta("mask_req", false) == mask:
		return
	bound_texture = current
	set_meta("crop", crop)
	set_meta("mask_req", mask)
	var grid: Vector2i = AoiSprite.cells(crop)
	size = AoiSprite.logical(data) / Vector2(grid)
	set_meta("source_kind", data["source_kind"])
	disabled = not data.has("texture")
	texture_click_mask = null
	texture_normal = null
	texture_hover = null
	texture_pressed = null
	texture_disabled = null
	if disabled:
		return
	if crop is Dictionary and BlueprintData.dict(crop).has("frames"):
		var frames: Dictionary = crop["frames"]
		texture_normal = AoiSprite.atlas(data, grid, BlueprintData.integer(frames["idle"]))
		texture_hover = AoiSprite.atlas(data, grid, BlueprintData.integer(frames["hover"]))
		texture_pressed = AoiSprite.atlas(data, grid, BlueprintData.integer(frames["pressed"]))
		if frames["disabled"] != frames["idle"]:
			texture_disabled = AoiSprite.atlas(data, grid, BlueprintData.integer(frames["disabled"]))
	elif crop is Dictionary and BlueprintData.dict(crop).has("index"):
		texture_normal = AoiSprite.atlas(data, grid, BlueprintData.integer(crop["index"]))
	else:
		texture_normal = AoiSprite.atlas(data, grid, 0)
		if grid.x * grid.y > 1:
			texture_hover = AoiSprite.atlas(data, grid, 1)
		if grid.x * grid.y > 2:
			texture_pressed = AoiSprite.atlas(data, grid, 2)
	if mask:
		var key: Array = [current.get_rid(), grid, (texture_normal as AtlasTexture).region]
		for fallback: Texture2D in [texture_hover, texture_pressed]:
			key.append((fallback as AtlasTexture).region if fallback != null else null)
		if mask_cache.has(key):
			texture_click_mask = mask_cache[key]
			return
		var bitmap: BitMap = BitMap.new()
		bitmap.create_from_image_alpha(texture_normal.get_image())
		if _empty_mask(bitmap) and texture_hover != null:
			bitmap.create_from_image_alpha(texture_hover.get_image())
		if _empty_mask(bitmap) and texture_pressed != null:
			bitmap.create_from_image_alpha(texture_pressed.get_image())
		texture_click_mask = null if _empty_mask(bitmap) else bitmap
		mask_cache[key] = texture_click_mask

func _empty_mask(bitmap: BitMap) -> bool:
	var msz: Vector2i = bitmap.get_size()
	return msz.x <= 0 or msz.y <= 0 or bitmap.get_true_bit_count() * 100 < msz.x * msz.y

func _has_point(point: Vector2) -> bool:
	if (disabled and not hover_action.is_valid()) or not Rect2(Vector2.ZERO, size).has_point(point):
		return false
	return texture_click_mask == null or texture_click_mask.get_bitv(Vector2i(point * Vector2(texture_click_mask.get_size()) / size))
