class_name AoiTextBox
extends RichTextLabel

var reveal_speed: float = 0.0
var reveal_elapsed: float = 0.0
var _reveal_active: bool = false

func start_reveal(cps: float) -> void:
	reveal_speed = cps
	reveal_elapsed = 0.0
	if cps <= 0.0:
		complete_reveal()
		return
	var total: int = get_total_character_count()
	visible_characters = mini(total, 1)
	_reveal_active = visible_characters < total

func step_reveal(delta: float) -> void:
	if not _reveal_active:
		return
	reveal_elapsed += delta
	var total: int = get_total_character_count()
	visible_characters = mini(total, 1 + floori(reveal_elapsed * reveal_speed))
	if visible_characters >= total:
		complete_reveal()

func is_revealing() -> bool:
	return _reveal_active and visible_characters >= 0 and visible_characters < get_total_character_count()

func complete_reveal() -> void:
	visible_characters = -1
	_reveal_active = false

func bind_text(spec: Dictionary, spans: Array, palette: Dictionary = {}) -> void:
	mouse_filter = MOUSE_FILTER_PASS if BlueprintData.flag(spec["scrollable"]) else MOUSE_FILTER_IGNORE
	scroll_active = BlueprintData.flag(spec["scrollable"])
	bbcode_enabled = true
	var pad: float = BlueprintData.number(spec["padding"])
	position += Vector2.ONE * pad
	size -= Vector2.ONE * pad * 2
	add_theme_font_size_override("normal_font_size", BlueprintData.integer(spec["font_size"]))
	add_theme_font_size_override("bold_font_size", BlueprintData.integer(spec["font_size"]))
	var markup: String = ""
	for span: Dictionary in spans:
		var run: String = str(span["text"]).replace("[", "[lb]")
		if span["underline"]:
			run = "[u]%s[/u]" % run
		if span["weight"] != null and BlueprintData.integer(span["weight"]) >= 600:
			run = "[b]%s[/b]" % run
		if span["size"] != null:
			run = "[font_size=%d]%s[/font_size]" % [BlueprintData.integer(span["size"]), run]
		if span["color"] != null and palette.has(str(span["color"])):
			run = "[color=%s]%s[/color]" % [palette[str(span["color"])], run]
		markup += run
	text = markup

func ink_fits() -> bool:
	var probe: SubViewport = SubViewport.new()
	probe.transparent_bg = true
	var margin: Vector2i = Vector2i(128, 128)
	probe.size = Vector2i(size) + 2 * margin
	var sample: RichTextLabel = duplicate() as RichTextLabel
	probe.render_target_update_mode = SubViewport.UPDATE_ONCE
	add_child(probe)
	for child: Node in sample.get_children():
		child.free()
	probe.add_child(sample)
	sample.position = Vector2(margin)
	sample.scroll_active = false
	sample.clip_contents = false
	sample.fit_content = true
	sample.size.y = probe.size.y - margin.y
	await RenderingServer.frame_post_draw
	var bounds: Rect2i = probe.get_texture().get_image().get_used_rect()
	print("ink ",bounds)
	probe.queue_free()
	return bounds.has_area() and Rect2i(margin, Vector2i(size)).encloses(bounds)
