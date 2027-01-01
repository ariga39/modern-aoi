extends CanvasLayer

const LANGS: Array[String] = ["zh", "ja", "en"]
const MODES: Array[String] = ["auto", "original", "hd"]

var shell: AoiViewportShell
var banner: PanelContainer = PanelContainer.new()
var entry: Button = Button.new()
var compact: Label = Label.new()
var backdrop: ColorRect = ColorRect.new()
var card: PanelContainer = PanelContainer.new()
var heading: Label = Label.new()
var details: Label = Label.new()
var notice: Label = Label.new()
var graphics: OptionButton = OptionButton.new()
var availability: Label = Label.new()
var language: OptionButton = OptionButton.new()
var game_text: OptionButton = OptionButton.new()
var streamer: CheckButton = CheckButton.new()
var fullscreen: CheckButton = CheckButton.new()
var grid: GridContainer = GridContainer.new()
var import_button: Button = Button.new()
var confirmation: VBoxContainer = VBoxContainer.new()
var explanation: Label = Label.new()
var overwrite: CheckBox = CheckBox.new()
var confirm_import: Button = Button.new()
var cancel_import: Button = Button.new()
var status: Label = Label.new()
var close_button: Button = Button.new()
var _info: Dictionary = {}
var _hd_dir: String = ""
var _mode: String = ""
var _text_index: int = 0
var _status_key: String = ""
var _import_report: Dictionary = {}

func _style(padding: int) -> StyleBoxFlat:
	var style: StyleBoxFlat = StyleBoxFlat.new()
	style.bg_color = Color("101e30f5")
	style.set_corner_radius_all(14)
	style.set_content_margin_all(padding)
	style.set_border_width_all(1)
	style.border_color = Color("40566e")
	return style

func _ready() -> void:
	shell = get_parent() as AoiViewportShell
	layer = 10
	var font: SystemFont = SystemFont.new()
	font.font_names = PackedStringArray(["Segoe UI", "Microsoft YaHei UI", "Yu Gothic UI", "Noto Sans CJK SC"])
	var ui: Theme = Theme.new()
	ui.default_font = font
	ui.default_font_size = 18

	banner.theme = ui
	banner.position = Vector2(16, 16)
	banner.add_theme_stylebox_override("panel", _style(8))
	add_child(banner)
	var bar: HBoxContainer = HBoxContainer.new()
	bar.add_theme_constant_override("separation", 14)
	banner.add_child(bar)
	bar.add_child(compact)
	bar.add_child(entry)
	entry.focus_mode = Control.FOCUS_NONE
	var _entry_connection: Error = entry.pressed.connect(shell.toggle_settings)

	backdrop.theme = ui
	backdrop.color = Color("030912aa")
	backdrop.mouse_filter = Control.MOUSE_FILTER_STOP
	backdrop.mouse_force_pass_scroll_events = false
	backdrop.hide()
	add_child(backdrop)
	backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var center: CenterContainer = CenterContainer.new()
	backdrop.add_child(center)
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	center.add_child(card)
	card.add_theme_stylebox_override("panel", _style(28))
	card.custom_minimum_size.x = 760
	var body: VBoxContainer = VBoxContainer.new()
	body.add_theme_constant_override("separation", 12)
	card.add_child(body)
	heading.add_theme_font_size_override("font_size", 26)
	heading.add_theme_color_override("font_color", Color("80e7d1"))
	body.add_child(heading)
	body.add_child(details)
	details.add_theme_font_size_override("font_size", 16)
	details.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	details.custom_minimum_size.x = 700
	notice.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	notice.custom_minimum_size.x = 700
	notice.add_theme_color_override("font_color", Color("bdd0e3"))
	body.add_child(notice)
	body.add_child(HSeparator.new())


	grid.columns = 2
	grid.add_theme_constant_override("v_separation", 10)
	grid.add_theme_constant_override("h_separation", 32)
	body.add_child(grid)
	_row(grid, "aoi.graphics", graphics)
	grid.add_child(Control.new())
	availability.add_theme_font_size_override("font_size", 16)
	availability.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	availability.custom_minimum_size.x = 400
	grid.add_child(availability)
	_row(grid, "aoi.language", language)
	_row(grid, "aoi.text", game_text)
	for label: String in ["简体中文", "日本語", "English"]:
		language.add_item(label)
	for mode: String in MODES:
		graphics.add_item(mode)
	game_text.fit_to_longest_item = false
	game_text.clip_text = true
	var _graphics_connection: Error = graphics.item_selected.connect(_graphics_selected)
	var _game_text_connection: Error = game_text.item_selected.connect(_text_selected)
	var _language_connection: Error = language.item_selected.connect(_language_selected)
	body.add_child(streamer)
	body.add_child(fullscreen)
	body.add_child(import_button)
	body.add_child(confirmation)
	confirmation.add_child(explanation)
	explanation.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	explanation.custom_minimum_size.x = 700
	confirmation.add_child(overwrite)
	var buttons: HBoxContainer = HBoxContainer.new()
	confirmation.add_child(buttons)
	buttons.add_child(confirm_import)
	buttons.add_child(cancel_import)
	var _start: Error = import_button.pressed.connect(_confirming.bind(true))
	var _cancel: Error = cancel_import.pressed.connect(_confirming.bind(false))
	var _import: Error = confirm_import.pressed.connect(_import_saves)
	_confirming(false)
	var _streamer_connection: Error = streamer.pressed.connect(shell.toggle_streamer)
	var _fullscreen_connection: Error = fullscreen.pressed.connect(shell.toggle_fullscreen)
	body.add_child(HSeparator.new())
	var footer: HBoxContainer = HBoxContainer.new()
	body.add_child(footer)
	status.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	status.custom_minimum_size.x = 400
	footer.add_child(status)
	footer.add_child(close_button)
	var _close_button_connection: Error = close_button.pressed.connect(shell.toggle_settings)
	_translate()

func _row(parent_grid: GridContainer, key: String, picker: OptionButton) -> void:
	var label: Label = Label.new()
	label.text = key
	parent_grid.add_child(label)
	picker.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	picker.custom_minimum_size.y = 38
	parent_grid.add_child(picker)

func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_translate()

func _translate() -> void:
	import_button.text = tr("aoi.import")
	explanation.text = tr("aoi.import_help")
	overwrite.text = tr("aoi.overwrite")
	confirm_import.text = tr("aoi.confirm_import")
	cancel_import.text = tr("aoi.cancel_import")
	compact.text = tr("aoi.compact")
	heading.text = tr("aoi.settings")
	entry.text = heading.text + "  (F1)"
	banner.reset_size()
	notice.text = tr("aoi.notice")
	streamer.text = tr("aoi.streamer") + "  (F9)"
	fullscreen.text = tr("aoi.fullscreen") + "  (F11)"
	close_button.text = tr("aoi.close") + "  (Esc / F1)"
	graphics.set_item_text(0, tr("aoi.auto"))
	graphics.set_item_text(1, tr("aoi.original"))
	graphics.set_item_text(2, tr("aoi.hd"))
	if _info.is_empty():
		return
	language.select(LANGS.find(shell.active_ui_lang))
	game_text.set_item_text(0, tr("aoi.japanese"))
	details.text = "%s   Modern Aoi v%s (%s %s)     ·     %s   Godot %s\n%s   %s     ·     %s   %s" % [
		tr("aoi.version"), _info["app_version"], tr("aoi.commit"), _info["git_commit"],
		tr("aoi.runtime"), Engine.get_version_info()["string"], tr("aoi.title"), _info["title_id"],
		tr("aoi.license"), _info["license"]]
	var folder: Variant = shell.portable_config.get("hd_path")
	availability.text = tr("aoi.ready") if not graphics.is_item_disabled(2) else tr("aoi.missing") % (str(folder) if folder != null else "modern-aoi/hd")
	availability.tooltip_text = _hd_dir
	if not _import_report.is_empty():
		_summary(_import_report)
	else:
		status.text = tr(_status_key) if not _status_key.is_empty() else ""

func _confirming(active: bool) -> void:
	confirmation.visible = active
	grid.visible = not active
	streamer.visible = not active
	fullscreen.visible = not active
	import_button.visible = not active and BlueprintData.flag(_info.get("save_import_available", false))
	overwrite.set_pressed_no_signal(false)
	if active:
		feedback("")

func _import_saves() -> void:
	var response: String = shell.bridge.import_original_saves_json(str(_info["legacy_save_dir"]), overwrite.button_pressed)
	var error: String = shell.loader.apply_update(response)
	_confirming(false)
	if not error.is_empty():
		feedback("aoi.import_error", error)
		return
	var update: Dictionary = JSON.parse_string(response)
	_summary(BlueprintData.dict(update["report"]))

func _summary(report: Dictionary) -> void:
	var skipped: Array = report["slots_skipped"]
	var reasons: PackedStringArray = []
	for item: Dictionary in skipped:
		var reason: String = item["reason"]
		var key: String = "aoi.existing_slot" if reason == "existing_slot" else "aoi.skip." + reason
		var localized: String = tr(key)
		if localized != key:
			reason = localized
		var _added: bool = reasons.append("%d · %s" % [item["slot"], reason])
	feedback("aoi.import_summary")
	_import_report = report
	status.text = tr(_status_key) % [report["read_imported"], report["unlocks_imported"], BlueprintData.array(report["slots_imported"]).size(), skipped.size()]
	status.tooltip_text = "\n".join(reasons)

func open() -> void:
	feedback("")
	_info = JSON.parse_string(shell.bridge.runtime_info_json())
	_confirming(false)
	if _info["hd_active"]:
		_hd_dir = _info["hd_path"]
	elif _hd_dir.is_empty() or not shell.portable_base_dir.is_empty():
		_hd_dir = _info["hd_dir"]
	var available: bool = BlueprintData.flag(_info["hd_available"]) or _hd_dir != _info["hd_dir"]
	graphics.set_item_disabled(2, not available)
	var automatic: bool = shell.portable_config.get("graphics", _mode) == "auto"
	_mode = "hd" if _info["hd_active"] else "original"
	if automatic and BlueprintData.flag(_info["hd_active"]) == available:
		_mode = "auto"
	graphics.select(MODES.find(_mode))
	game_text.clear()
	game_text.add_item(tr("aoi.japanese"))
	game_text.set_item_metadata(0, "")
	_text_index = 0
	var active: String = _info["translation_path"]
	for file: Dictionary in _info["available_translations"]:
		game_text.add_item(str(file["file"]))
		game_text.set_item_metadata(game_text.item_count - 1, file["path"])
		if file["path"] == active:
			_text_index = game_text.item_count - 1
	if not active.is_empty() and _text_index == 0:
		_text_index = game_text.item_count
		game_text.add_item(active.get_file())
		game_text.set_item_metadata(_text_index, active)
	game_text.select(_text_index)
	streamer.set_pressed_no_signal(shell.streamer_on)
	sync_fullscreen()
	if _info["config_error"] != null:
		feedback("aoi.config_error", str(_info["config_error"]))
	_translate()
	# Containers finish layout at idle. Until then controls overlap at the origin.
	card.mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_DISABLED
	backdrop.show()
	card.set_deferred("mouse_behavior_recursive", Control.MOUSE_BEHAVIOR_INHERITED)

func sync_fullscreen() -> void:
	fullscreen.set_pressed_no_signal(DisplayServer.window_get_mode() in [
		DisplayServer.WINDOW_MODE_FULLSCREEN, DisplayServer.WINDOW_MODE_EXCLUSIVE_FULLSCREEN])
	fullscreen.disabled = not BlueprintData.array(shell.loader.view["available_actions"]).has("ui:fullscreen")

func feedback(key: String, error: String = "") -> void:
	_import_report = {}
	_status_key = key
	status.text = tr(key) if not key.is_empty() else ""
	status.tooltip_text = error
	status.add_theme_color_override("font_color", Color("80e7d1") if error.is_empty() else Color("ffb795"))

func _language_selected(index: int) -> void:
	var lang: String = shell.apply_ui_lang(LANGS[index])
	shell.save_setting("ui_lang", lang)

func _graphics_selected(index: int) -> void:
	var hd: bool = index == 2 or (index == 0 and not graphics.is_item_disabled(2))
	var error: String = shell.apply_hd_pack(_hd_dir if hd else "")
	if not error.is_empty():
		graphics.select(MODES.find(_mode))
		feedback("aoi.switch_error", error)
		return
	_mode = MODES[index]
	shell.save_setting("graphics", _mode)

func _text_selected(index: int) -> void:
	var path: String = game_text.get_item_metadata(index)
	var error: String = shell.apply_translations(path)
	if not error.is_empty():
		game_text.select(_text_index)
		feedback("aoi.switch_error", error)
		return
	_text_index = index
	shell.save_setting("translation", null if path.is_empty() else path.get_file())
