class_name AoiRangeSlider
extends Control

var track: AoiSprite = AoiSprite.new()
var thumb: AoiSprite = AoiSprite.new()
var dragging: bool = false
var commit: Callable
var start_commit: Callable
var spec: Dictionary
var preview: float
var saved: float

func _ready() -> void:
	add_child(track)
	add_child(thumb)

func bind_range(node: Dictionary, rail: Dictionary, knob: Dictionary, value: float) -> void:
	spec = node
	track.bind_sprite(rail, "Full")
	thumb.bind_sprite(knob, "Full")
	size = track.size.max(thumb.size)
	saved = value
	if not dragging:
		display(saved)

func display(value: float) -> void:
	preview = value
	thumb.position = (size - thumb.size) * Vector2(inverse_lerp(BlueprintData.number(spec["min"]), BlueprintData.number(spec["max"]), value), 0.5)

func cancel() -> void:
	dragging = false
	display(saved)

func _gui_input(event: InputEvent) -> void:
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click and click.button_index == MOUSE_BUTTON_LEFT:
		if click.pressed:
			dragging = true
			start_commit = commit
			move_thumb(click.position.x)
		elif dragging:
			dragging = false
			move_thumb(click.position.x)
			start_commit.call(preview)
	elif dragging and event is InputEventMouseMotion:
		move_thumb((event as InputEventMouseMotion).position.x)

func move_thumb(x: float) -> void:
	var ratio: float = clampf((x - thumb.size.x * 0.5) / (size.x - thumb.size.x), 0, 1)
	var low: float = BlueprintData.number(spec["min"])
	var high: float = BlueprintData.number(spec["max"])
	display(clampf(low + snappedf((high - low) * ratio, BlueprintData.number(spec["step"])), low, high))
