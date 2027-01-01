class_name AoiNineSlicePopup
extends Control

var edit: LineEdit
var submitted: bool = false
var confirm: Callable

func bind_popup(spec: Dictionary, pieces: Array[Dictionary], values: Dictionary) -> void:
	var rule: Dictionary = spec["placement"]
	AoiSprite.place(self, rule)
	if BlueprintData.flag(spec.get("edge_strips", false)):
		_bind_strips(pieces, rule)
	else:
		_bind_slices(pieces, rule)
	if spec["input_box"] != null:
		var box: Dictionary = spec["input_box"]
		edit = LineEdit.new()
		add_child(edit)
		var r: Array = box["rect"]
		edit.position = Vector2(BlueprintData.number(r[0]), BlueprintData.number(r[1]))
		edit.size = Vector2(BlueprintData.number(r[2]), BlueprintData.number(r[3]))
		edit.text = values[box["value_key"]]
		if edit.text_submitted.connect(submit) != OK:
			push_error("Signal connection failed")
		edit.grab_focus()

func reset_submit() -> void:
	submitted = false

func submit(_text: String = "") -> void:
	if not submitted:
		submitted = true
		confirm.call(edit.text)

func _bind_strips(pieces: Array[Dictionary], rule: Dictionary) -> void:
	var left: float = BlueprintData.number(rule["margin_l"])
	var top: float = BlueprintData.number(rule["margin_t"])
	var right: float = BlueprintData.number(rule["margin_r"])
	var bottom: float = BlueprintData.number(rule["margin_b"])
	var rects: Array[Rect2] = [
		Rect2(Vector2.ZERO, size),
		Rect2(0, 0, size.x - right, top),
		Rect2(size.x - right, 0, right, size.y - bottom),
		Rect2(left, size.y - bottom, size.x - left, bottom),
		Rect2(0, top, left, size.y - top),
	]
	for i: int in pieces.size():
		var tile: AoiSprite = AoiSprite.new()
		add_child(tile)
		tile.position = rects[i].position
		var source: Vector2 = Vector2.ZERO
		if i == 0:
			var limit: Vector2 = AoiSprite.logical(pieces[i]) - rects[i].size
			source = position.clamp(Vector2.ZERO, limit.max(Vector2.ZERO))
		elif i >= 3:
			source = AoiSprite.logical(pieces[i]) - rects[i].size
		tile.bind_sprite(pieces[i], {"region": Rect2(source, rects[i].size)})

func _bind_slices(pieces: Array[Dictionary], rule: Dictionary) -> void:
	var xs: Array = [0, rule["margin_l"], size.x - BlueprintData.number(rule["margin_r"]), size.x]
	var ys: Array = [0, rule["margin_t"], size.y - BlueprintData.number(rule["margin_b"]), size.y]
	var kinds: Array[int] = [4,1,4,2,0,2,4,3,4]
	for i: int in 9:
		var tile: AoiSprite = AoiSprite.new()
		var x: int = i % 3
		var y: int = floori(i / 3.0)
		add_child(tile)
		tile.bind_sprite(pieces[kinds[i]], "Full")
		tile.position = Vector2(BlueprintData.number(xs[x]), BlueprintData.number(ys[y]))
		tile.size = Vector2(BlueprintData.number(xs[x+1]), BlueprintData.number(ys[y+1])) - tile.position
		tile.flip_h = x == 2
		tile.flip_v = y == 2 and x != 1
