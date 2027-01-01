class_name AoiNineSlicePopup
extends Control

var edit: LineEdit
var submitted: bool = false
var confirm: Callable

func bind_popup(spec: Dictionary, pieces: Array[Dictionary], values: Dictionary) -> void:
	var rule: Dictionary = spec["placement"]
	AoiSprite.place(self, rule)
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
