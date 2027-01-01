extends "res://common/AoiViewportShell.gd"

func _init() -> void:
	title_id = "kaitou"
	key_actions = [
		"nav:up", "nav:down", "nav:left", "nav:right", "nav:l", "nav:r",
		"confirm", "cancel", "skip_hold", "open:option",
	]
	confirm_actions = ["advance", "calendar:confirm", "logo:skip"]
	cancel_actions = [
		"modal:cancel", "detail:close", "back", "keyconfig:back", "extra:back",
		"cards:cancel", "growth:close", "ranking:close", "treasures:close",
		"combos:close", "prepara:close",
	]
	option_actions = ["office:option", "open:option"]
	active_tick_screens = ["Logo", "InfiltrationWnd"]

func _sync_page() -> void:
	super._sync_page()
	# The advance hit mask shares the message backing. Draw the backing only once.
	var advance: AoiSpriteButton = loader.find_child("msg_advance", true, false) as AoiSpriteButton
	if advance != null:
		advance.self_modulate.a = 0.0

func _ready() -> void:
	var args: PackedStringArray = OS.get_cmdline_user_args()
	var error: String = boot_shell(
		args[0] if args.size() > 0 else "",
		args[1] if args.size() > 1 else OS.get_user_data_dir().path_join(title_id),
		args[2] if args.size() > 2 else "",
		args[3] if args.size() > 3 else "",
		args.size() > 4 and args[4] == "1",
	)
	if not error.is_empty():
		push_error("Boot failed: " + error)
