class_name AoiAudioBus
extends Node

const CHANNELS: Array[String] = ["bgm", "se", "ve", "voice"]
var levels: Dictionary = {}

var focus_attenuation_db: float = 0.0
var keep_voice_on_advance: bool = false

func set_focus_attenuation(db: float) -> void:
	focus_attenuation_db = db
	_refresh_levels()

func _volume(channel: String) -> float:
	return maxf(-80.0, BlueprintData.number(levels[channel]) + focus_attenuation_db)

func _refresh_levels() -> void:
	for player: AudioStreamPlayer in get_children():
		player.volume_db = _volume(str(player.get_meta("channel")))

func is_channel_playing(channel: String) -> bool:
	for player: AudioStreamPlayer in get_children():
		if player.get_meta("channel") == channel and player.playing:
			return true
	return false

func stop_channel(channel: String) -> void:
	for player: AudioStreamPlayer in get_children():
		if player.get_meta("channel") == channel:
			player.stop()
			player.stream = null
			player.free()

func apply_settings(bridge: AoiBridge) -> void:
	var settings: Dictionary = JSON.parse_string(bridge.audio_settings_json())
	for i: int in CHANNELS.size():
		var volume: float = BlueprintData.number(settings["volumes"][i])
		levels[CHANNELS[i]] = -80.0 if settings["muted"][i] or volume <= 0.0 else linear_to_db(volume / 100.0)
	_refresh_levels()

func consume(bridge: AoiBridge) -> void:
	var commands: Array = JSON.parse_string(bridge.drain_audio_json())
	consume_commands(bridge, commands)

func consume_commands(bridge: AoiBridge, commands: Array) -> void:
	for cmd: Dictionary in commands:
		var channel: String = cmd["channel"]
		if channel in ["pause-bgm", "resume-bgm"]:
			for active: AudioStreamPlayer in get_children():
				if active.get_meta("channel") == "bgm":
					active.stream_paused = channel == "pause-bgm"
			continue
		if channel in ["bgm", "voice"] or channel.begins_with("stop-"):
			stop_channel(channel.trim_prefix("stop-"))
		if channel.begins_with("stop-"):
			continue
		var source: String = str(cmd.get("source", channel))
		if cmd.get("source") == null or source.is_empty():
			source = channel
		var stream: AudioStream = bridge.load_audio(source, str(cmd["cue"]))
		if stream:
			var player: AudioStreamPlayer = AudioStreamPlayer.new()
			player.stream = stream
			player.volume_db = _volume(channel)
			player.set_meta("channel", channel)
			player.set_meta("source", source)
			player.set_meta("cue", cmd["cue"])
			add_child(player)
			var on_finish: Callable = player.play if channel == "bgm" else _release_finished.bind(player)
			if player.finished.connect(on_finish) != OK:
				push_error("Signal connection failed")
			player.play()

func _release_finished(player: AudioStreamPlayer) -> void:
	player.stop()
	player.stream = null
	player.queue_free()

func invalidate(bridge: AoiBridge) -> void:
	for player: AudioStreamPlayer in get_children():
		var cue: String = str(player.get_meta("cue"))
		var voice: bool = player.get_meta("channel") == "voice"
		if not bridge.audio_allowed(str(player.get_meta("source")), cue) or (voice and not bridge.audio_allowed("voice", cue)):
			player.stop()
			player.stream = null
			player.queue_free()

func stop_all() -> void:
	for player: AudioStreamPlayer in get_children():
		player.stop()
		player.stream = null
		player.free()

func _exit_tree() -> void:
	stop_all()
