extends Control

const DEFAULT_SCENE: PackedScene = preload("res://titles/kaitou/main.tscn")
const SCENES: Dictionary = {"kaitou": DEFAULT_SCENE}

func _ready() -> void:
	if not OS.get_cmdline_user_args().is_empty():
		add_child(DEFAULT_SCENE.instantiate())
		return
	var base_dir: String = OS.get_executable_path().get_base_dir()
	if OS.has_feature("editor"):
		base_dir = ProjectSettings.globalize_path("res://")
	var setup: Dictionary = JSON.parse_string(AoiBridge.new().load_portable_setup_json(base_dir))
	var scene: PackedScene = SCENES.get(setup.get("detected_title", ""))
	var shell: AoiViewportShell = scene.instantiate() as AoiViewportShell if scene else AoiViewportShell.new()
	if setup.get("detected_title") == "maken":
		shell.confirm_actions.append("logo:skip")
	shell.auto_boot = false
	shell.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(shell)
	var error: String = shell.boot_portable(base_dir, setup)
	if not error.is_empty():
		shell.queue_free()
		_show_error(error, not setup.has("config"))
		return
	print("Modern Aoi ready: ", shell.loader.view["screen_id"])

func _show_error(error: String, config_error: bool) -> void:
	var font: SystemFont = SystemFont.new()
	font.font_names = PackedStringArray(["Segoe UI", "Microsoft YaHei UI", "Yu Gothic UI", "Noto Sans CJK SC"])
	var ui: Theme = Theme.new()
	ui.default_font = font
	ui.default_font_size = 18
	var card: VBoxContainer = VBoxContainer.new()
	card.theme = ui
	card.custom_minimum_size.x = 760
	card.add_theme_constant_override("separation", 24)
	var center: CenterContainer = CenterContainer.new()
	add_child(center)
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	center.add_child(card)
	var heading: Label = Label.new()
	heading.text = tr("aoi.config_error" if config_error else "aoi.boot_error")
	heading.add_theme_font_size_override("font_size", 32)
	card.add_child(heading)
	var help: Label = Label.new()
	help.text = tr("aoi.boot_help")
	help.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	help.add_theme_font_size_override("font_size", 21)
	card.add_child(help)
	var detail: Label = Label.new()
	detail.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
	detail.text = error
	detail.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	detail.max_lines_visible = 8
	detail.modulate = Color("aec3da")
	card.add_child(detail)
	var quit_button: Button = Button.new()
	quit_button.text = tr("aoi.quit")
	quit_button.custom_minimum_size = Vector2(160, 48)
	quit_button.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	card.add_child(quit_button)
	var _connected: int = quit_button.pressed.connect(get_tree().quit)
	quit_button.grab_focus()
	print("Modern Aoi boot error: ", heading.text, " / ", help.text, " / ", quit_button.text)
