class_name AoiScrollList
extends ScrollContainer

var content: Control = Control.new()
var by_id: Dictionary[String, Control] = {}
var hovered: String = ""

func _ready() -> void:
	horizontal_scroll_mode = SCROLL_MODE_DISABLED
	add_child(content)

func populate(items: Array, height: int, request: Callable) -> void:
	var next: Dictionary[String, Control] = {}
	content.custom_minimum_size = Vector2(size.x - 18, items.size() * height)
	for i: int in items.size():
		var item: Dictionary = items[i]
		var key: String = item["instance_id"]
		var row: Control = by_id.get(key)
		if row == null:
			row = Control.new()
			row.set_meta("list_row", key)
			content.add_child(row)
			if row.mouse_entered.connect(func() -> void: hovered = key) != OK:
				push_error("Signal connection failed")
			if row.mouse_exited.connect(func() -> void: hovered = "") != OK:
				push_error("Signal connection failed")
			row.add_child(AoiSprite.new())
			row.add_child(Label.new())
		row.set_meta("item_entry", item)
		next[key] = row
		row.position.y = i * height
		row.size = Vector2(size.x - 18, height)
		var thumb: AoiSprite = row.get_child(0) as AoiSprite
		var caption: Label = row.get_child(1) as Label
		caption.mouse_filter = MOUSE_FILTER_IGNORE
		caption.text = item["label"]
		var has_thumb: bool = item["thumbnail"] != null
		caption.position = Vector2(height + 6 if has_thumb else 8, height * 0.24)
		row.modulate = Color.WHITE if BlueprintData.flag(item.get("enabled", true)) else Color(0.55, 0.58, 0.65)
		thumb.set_meta("item_id", key)
		thumb.visible = has_thumb
		if not has_thumb:
			thumb.texture = null
		elif thumb.texture == null or thumb.get_meta("media", {}) != item["thumbnail"]:
			thumb.texture = null
			request.call(thumb, key, item["thumbnail"])
	for key: String in by_id:
		if not next.has(key):
			var old: Control = by_id[key]
			content.remove_child(old)
			old.queue_free()
	by_id = next
