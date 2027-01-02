extends Control

var loader: BlueprintLoader
var state: Dictionary = {}
var images: Dictionary = {}
var starts: Dictionary = {}
var visible_images: Dictionary = {}
var camera: Vector2
var bounds: Vector2
var origin: Vector2
var generation: int = -1
var elapsed: float = 0.0
const FRAME_SECONDS: float = 4.0 / 60.0
var next_frame: float = 0.0
var defeats: Array[Dictionary] = []

func _process(delta: float) -> void:
	if state.is_empty() or state["player"] == null:
		return
	elapsed += delta
	if elapsed >= next_frame:
		queue_redraw()

func _step(start: float) -> int:
	var index: int = floori((elapsed - start) / FRAME_SECONDS)
	next_frame = minf(next_frame, start + (index + 1) * FRAME_SECONDS)
	return index

func _init() -> void:
	clip_contents = true
	mouse_filter = MOUSE_FILTER_STOP

static func _point(value: Variant) -> Vector2:
	var pair: Array = BlueprintData.array(value)
	return Vector2(BlueprintData.number(pair[0]), BlueprintData.number(pair[1]))

static func _origin(image: Dictionary) -> Vector2:
	return Vector2(BlueprintData.number(image["origin_x"]), BlueprintData.number(image["origin_y"]))

func _image(media: Dictionary) -> Dictionary:
	var key: String = str(media["archive"]) + "/" + str(media["entry"])
	visible_images[key] = true
	if not images.has(key):
		images[key] = loader.bridge.load_transient_sprite(str(media["archive"]), str(media["entry"]))
	return images[key]

func bind(source: BlueprintLoader, data: Dictionary) -> void:
	loader = source
	size = source.size
	if state.get("id") != data["id"] or generation != source.generation:
		state = {}
		images.clear()
		visible_images.clear()
		elapsed = 0.0
		starts.clear()
		defeats.clear()
		generation = source.generation
		var raster: Dictionary = _image(BlueprintData.dict(data["raster"]))
		if not raster.has("texture"):
			state.clear()
			queue_redraw()
			return
		origin = _origin(raster)
		bounds = (AoiSprite.logical(raster) - size).max(Vector2.ZERO)
		camera = (bounds / 2.0).floor()
	var active: Dictionary = {}
	for sprite: Dictionary in BlueprintData.array(data["sprites"]):
		if not sprite.has("slot"):
			continue
		var instance: String = str(sprite.get("instance", sprite["slot"]))
		var serial: int = int(BlueprintData.number(sprite["serial"]))
		var previous: Dictionary = starts.get(instance, {})
		active[instance] = previous if previous.get("serial") == serial else {"serial":serial, "start":elapsed}
	if state.get("id") == data["id"]:
		var killed: bool = data["kills"] > state.get("kills", 0)
		for sprite: Dictionary in BlueprintData.array(state["sprites"]):
			if sprite.has("defeat") and (killed or sprite.has("summoned")) and not active.has(sprite["instance"]):
				defeats.append({"media":sprite["defeat"], "pos":sprite["pos"], "start":elapsed})
	starts = active
	state = data
	queue_redraw()

func _gui_input(event: InputEvent) -> void:
	if state.is_empty():
		return
	if event is InputEventMouseMotion:
		var motion: InputEventMouseMotion = event as InputEventMouseMotion
		if motion.button_mask & MOUSE_BUTTON_MASK_MIDDLE:
			_pan(-motion.relative)
	elif event is InputEventMouseButton and event.is_pressed():
		var button: InputEventMouseButton = event as InputEventMouseButton
		match button.button_index:
			MOUSE_BUTTON_LEFT:
				if not BlueprintData.array(loader.view["available_actions"]).has("board:select"):
					return
				var point: Vector2 = (button.position + camera - origin).floor()
				loader.send("board:select", [int(point.x), int(point.y)])
			MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN:
				var axis: Vector2 = Vector2.RIGHT if button.shift_pressed else Vector2.DOWN
				_pan(axis * (-58 if button.button_index == MOUSE_BUTTON_WHEEL_UP else 58))

func _pan(delta: Vector2) -> void:
	camera = (camera + delta).round().clamp(Vector2.ZERO, bounds)
	queue_redraw()

func _paint(media: Variant, point: Vector2, anchored: bool = true, step: int = 0, alpha: float = 1.0) -> void:
	if media == null:
		return
	var data: Dictionary = _image(BlueprintData.dict(media))
	if not data.has("texture"):
		return
	var pos: Vector2 = point - _origin(data) if anchored else point
	var logical: Vector2 = AoiSprite.logical(data)
	var cell: Vector2 = Vector2(BlueprintData.number(data["cell_w"]), BlueprintData.number(data["cell_h"]))
	if cell.x <= 0 or cell.y <= 0 or cell.x > logical.x or cell.y > logical.y:
		return
	var grid: Vector2i = Vector2i(logical / cell)
	var index: int = 0
	var frames: Variant = BlueprintData.dict(media).get("frames")
	if frames != null:
		var order: Array = BlueprintData.array(frames)
		index = int(BlueprintData.number(order[step % order.size()]))
		if index < 0 or index >= grid.x * grid.y:
			return
	var dest: Rect2 = Rect2(pos, cell)
	var texture: Texture2D = data["texture"]
	var scale_factor: Vector2 = texture.get_size() / Vector2(BlueprintData.number(data["logical_w"]), BlueprintData.number(data["logical_h"]))
	var region: Rect2 = Rect2(Vector2(index % grid.x, floori(float(index) / grid.x)) * cell * scale_factor, cell * scale_factor)
	draw_texture_rect_region(texture, dest, region, Color(1, 1, 1, alpha))

static func _duration(layers: Array) -> int:
	if layers.is_empty() or layers[0]["frames"] == null:
		return 0
	return BlueprintData.array(layers[0]["frames"]).size()

func _draw() -> void:
	if state.is_empty():
		return
	next_frame = INF
	visible_images.clear()
	_paint(state["background"], Vector2.ZERO, false)
	_paint(state["raster"], -camera, false)
	var offset: Vector2 = origin - camera
	for tile: Dictionary in BlueprintData.array(state["tiles"]):
		var pos: Vector2 = offset + _point(tile["pos"])
		if state["player"] != null and state["selected"] == state["player"] and tile["cost"] != null:
			_paint(state["highlight"], pos)
		if state["selected"] == tile["index"]:
			_paint(state["target"], pos)
	for sprite: Dictionary in BlueprintData.array(state["sprites"]):
		var layers: Array = BlueprintData.array(sprite["layers"])
		var step: int = 0
		if sprite.has("slot"):
			var timing: Dictionary = starts[str(sprite.get("instance", sprite["slot"]))]
			var motion: Array = BlueprintData.array(sprite["motion"])
			var age: int = _step(BlueprintData.number(timing["start"]))
			var duration: int = _duration(motion)
			if sprite["phase"] == "defeat" and age >= duration:
				continue
			if sprite["phase"] == "windup":
				step = 0
			elif age < duration:
				layers = motion
				step = age
			else:
				step = age - duration
		for layer: Dictionary in layers:
			_paint(layer, offset + _point(sprite["pos"]), true, step)
	for i: int in range(defeats.size() - 1, -1, -1):
		var retired: Dictionary = defeats[i]
		var age: int = _step(BlueprintData.number(retired["start"]))
		if age >= _duration([retired["media"]]):
			defeats.remove_at(i)
		else:
			_paint(retired["media"], offset + _point(retired["pos"]), true, age)
	_draw_minimap()
	for key: String in images.keys():
		if not visible_images.has(key):
			var _removed: bool = images.erase(key)

func _draw_minimap() -> void:
	var rooms: Array = state["rooms"]
	if rooms.is_empty():
		return
	var extent: Rect2 = Rect2(_point(rooms[0]), Vector2.ZERO)
	for room: Array in rooms:
		extent = extent.expand(_point(room))
	var center: Vector2 = size - Vector2(190, 102)
	var transform: Transform2D = Transform2D(PI / 4.0, Vector2.ZERO).scaled(Vector2(2, 1))
	var offset: Vector2 = center - transform * ((extent.get_center() + Vector2(0.5, 0.5)) * 16)
	draw_set_transform_matrix(Transform2D(transform.x, transform.y, offset))
	for room: Array in rooms:
		var walls: int = int(BlueprintData.number(room[2]))
		if walls < 0:
			continue
		var alpha: float = BlueprintData.number(room[3]) / 255.0
		var pos: Vector2 = _point(room) * 16
		_paint(state["floor"], pos, false, 0, alpha)
		for i: int in 4:
			if (walls & (1 << i)) != 0:
				_paint(state["walls"][i], pos, false, 0, alpha)
	draw_set_transform_matrix(Transform2D.IDENTITY)
	_paint(state["marker"], center + transform * ((_point(state["room"]) - extent.get_center()) * 16) - Vector2(8, 8), false)
