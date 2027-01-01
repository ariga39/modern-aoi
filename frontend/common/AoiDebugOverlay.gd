class_name AoiDebugOverlay
extends CanvasLayer

const TRACE_PATH: String = "user://aoi_trace.json"
var loader: BlueprintLoader
var label: Label = Label.new()
var elapsed: float = 0.0
var notice: String = ""

func _init() -> void:
	layer = 100
	visible = false
	var panel: PanelContainer = PanelContainer.new()
	panel.position = Vector2(12, 12)
	panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var style: StyleBoxFlat = StyleBoxFlat.new()
	style.bg_color = Color(0.03, 0.05, 0.09, 0.93)
	style.set_content_margin_all(12)
	panel.add_theme_stylebox_override("panel", style)
	add_child(panel)
	panel.add_child(label)
	set_process(false)

func attach(target: BlueprintLoader) -> void:
	loader = target

func toggle() -> void:
	visible = not visible
	set_process(visible)
	if visible:
		_refresh()

func dump_trace() -> String:
	var file: FileAccess = FileAccess.open(TRACE_PATH, FileAccess.WRITE)
	var saved: bool = false
	if file != null:
		saved = file.store_string(loader.bridge.export_trace_json())
		file.close()
	notice = "Saved " + TRACE_PATH if saved else "Trace export failed"
	if visible:
		_refresh()
	return TRACE_PATH if saved else ""

func _process(delta: float) -> void:
	elapsed += delta
	if elapsed >= 0.25:
		_refresh()

func _refresh() -> void:
	elapsed = 0.0
	var s: Dictionary = loader.profiler_summary()
	label.text = "\n".join([
		"%d FPS    %s    rev %d" % [s.fps, s.screen_id, s.screen_rev],
		"Boot %.1f ms    registry %.1f    translations %.1f    HD %.1f    session %.1f" % [
			s.boot_total_ms, s.registry_open_ms, s.translations_ms, s.hd_scan_ms, s.session_new_ms],
		"Dispatch %.2f ms    render %.2f ms    audio %.2f ms" % [
			s.last_dispatch_ms, s.last_render_ms, s.last_audio_ms],
		"Sprites    %d hits    %d misses    %.2f ms" % [s.sprite_hits, s.sprite_misses, s.sprite_total_ms],
		"Audio      %d hits    %d misses    %.2f ms" % [s.audio_hits, s.audio_misses, s.audio_total_ms],
		notice if not notice.is_empty() else "F3  Hide     F4  Export trace",
	])
