class_name AoiDigitStrip
extends Control

const GLYPH_MAP: String = "0123456789+-/%"

func _ready() -> void:
	mouse_filter = MOUSE_FILTER_IGNORE

func bind_digits(data: Dictionary, spec: Dictionary, value: String) -> void:
	mouse_filter = MOUSE_FILTER_IGNORE
	for child: Node in get_children():
		child.free()
	var glyph: Vector2 = Vector2(BlueprintData.number(spec["glyph_w"]), BlueprintData.number(spec["glyph_h"]))
	size = Vector2(glyph.x * value.length(), glyph.y)
	if not data.has("texture"):
		return
	var tex: Texture2D = data["texture"]
	var log_sz: Vector2 = AoiSprite.logical(data)
	var scale: Vector2 = Vector2(
		tex.get_size().x / maxf(log_sz.x, 1.0),
		tex.get_size().y / maxf(log_sz.y, 1.0)
	)
	var max_cols: int = maxi(1, floori(log_sz.x / maxf(glyph.x, 1.0)))
	for i: int in value.length():
		var ch: String = value.substr(i, 1)
		if ch == " ":
			continue
		var idx: int = GLYPH_MAP.find(ch)
		if idx < 0 or idx >= max_cols:
			continue
		var part: AtlasTexture = AtlasTexture.new()
		part.atlas = tex
		part.region = Rect2(Vector2(idx * glyph.x, 0.0) * scale, glyph * scale)
		part.filter_clip = true
		var digit: TextureRect = TextureRect.new()
		digit.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		digit.mouse_filter = MOUSE_FILTER_IGNORE
		digit.texture = part
		digit.position.x = i * glyph.x
		digit.size = glyph
		add_child(digit)
