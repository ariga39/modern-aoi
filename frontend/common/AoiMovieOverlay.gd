extends ColorRect

var loader: BlueprintLoader
var picture: TextureRect = TextureRect.new()
var player: AudioStreamPlayer = AudioStreamPlayer.new()
var first_frame_shown: bool = false
var last_error: String = ""
var active_request_id: int = -1
var _elapsed: float = 0.0
var _generation: int = -1
var _pending_pcm: PackedVector2Array = PackedVector2Array()
var _sample_rate: int = 0

func _ready() -> void:
	hide()
	z_index = RenderingServer.CANVAS_ITEM_Z_MAX
	color = Color.BLACK
	mouse_filter = MOUSE_FILTER_STOP
	picture.mouse_filter = MOUSE_FILTER_IGNORE
	picture.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	picture.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	add_child(picture)
	picture.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(player)

func sync(values: Dictionary) -> void:
	if not BlueprintData.flag(values.get("movie_active", false)):
		_close()
		return
	var request: int = BlueprintData.integer(values["media_request_id"])
	if request == active_request_id:
		if loader.generation != _generation:
			# Policy invalidation closes the decoder in the bridge.
			_fail("Movie interrupted by policy change")
		return
	_close()
	active_request_id = request
	_generation = loader.generation
	first_frame_shown = false
	last_error = ""
	_elapsed = 0.0
	size = loader.size
	var result: Dictionary = loader.bridge.movie_open(str(values["movie_file"]), request)
	if not result["ok"]:
		_fail(str(result["error"]))
		return
	show()
	_sample_rate = result["sample_rate"]
	if _sample_rate > 0:
		var generator: AudioStreamGenerator = AudioStreamGenerator.new()
		generator.mix_rate = _sample_rate
		generator.buffer_length = 0.5
		player.stream = generator
		player.volume_db = loader.audio._volume("bgm")
		player.play()

func _process(delta: float) -> void:
	if active_request_id < 0:
		return
	if not last_error.is_empty():
		_finish("movie:complete", active_request_id)
		return
	var result: Dictionary = loader.bridge.movie_poll(_elapsed)
	_elapsed += delta
	if not str(result["error"]).is_empty():
		_fail(str(result["error"]))
		return
	if result["request_id"] != active_request_id:
		return
	if result["has_frame"]:
		var pixels: PackedByteArray = result["frame"]
		var width: int = result["width"]
		var height: int = result["height"]
		var frame: Image = Image.create_from_data(width, height, false, Image.FORMAT_RGBA8, pixels)
		if picture.texture == null:
			picture.texture = ImageTexture.create_from_image(frame)
		else:
			(picture.texture as ImageTexture).update(frame)
		first_frame_shown = true
	if player.playing:
		player.volume_db = loader.audio._volume("bgm")
		var pcm: PackedVector2Array = result["pcm"]
		_feed_audio(pcm)
	if result["eof"]:
		_finish("movie:complete", active_request_id)

func _feed_audio(pcm: PackedVector2Array) -> void:
	_pending_pcm.append_array(pcm)
	var playback: AudioStreamGeneratorPlayback = player.get_stream_playback() as AudioStreamGeneratorPlayback
	var count: int = mini(_pending_pcm.size(), playback.get_frames_available())
	if count > 0 and playback.push_buffer(_pending_pcm.slice(0, count)):
		_pending_pcm = _pending_pcm.slice(count)
	# Keep at most one second of recent audio if the device falls behind.
	if _pending_pcm.size() > _sample_rate:
		_pending_pcm = _pending_pcm.slice(-_sample_rate)

func skip() -> void:
	_finish("movie:skip", active_request_id)

func _finish(target: String, request: int) -> void:
	if request < 0 or request != active_request_id:
		return
	_close()
	loader.send(target, request)

func _fail(message: String) -> void:
	# Dispatch on the next frame, outside the loader's render signal.
	last_error = message
	_release()

func _release() -> void:
	hide()
	_pending_pcm.clear()
	_sample_rate = 0
	player.stop()
	player.stream = null
	picture.texture = null
	loader.bridge.movie_close()

func _close() -> void:
	if active_request_id >= 0:
		active_request_id = -1
		_release()

func _exit_tree() -> void:
	_close()
