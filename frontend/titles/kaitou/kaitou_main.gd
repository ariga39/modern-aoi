extends "res://common/AoiViewportShell.gd"

func _init() -> void:
	title_id = "kaitou"
	default_keys = [KEY_UP, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_Q, KEY_E]
	key_actions = [
		"nav:up", "nav:down", "nav:left", "nav:right", "nav:l", "nav:r",
		"confirm", "cancel", "skip_hold", "open:option",
	]
	confirm_actions = ["advance", "calendar:confirm", "logo:skip"]
	keyboard_confirm_actions = ["office:confirm", "map:confirm", "raid:confirm_card", "raid:confirm_room"]
	cancel_actions = [
		"modal:cancel", "detail:close", "back", "keyconfig:back", "extra:back",
		"cards:cancel", "growth:close", "ranking:close", "treasures:close",
		"combos:close", "prepara:close",
	]
	option_actions = ["office:option", "open:option"]
	active_tick_screens = ["Logo", "InfiltrationWnd"]

func _key_action(code: Key, bindings: Array) -> String:
	var keypad: Array[Key] = [KEY_KP_8, KEY_KP_2, KEY_KP_4, KEY_KP_6, KEY_KP_7, KEY_KP_9, KEY_KP_PERIOD, KEY_KP_0, KEY_KP_1, KEY_KP_3]
	var index: int = keypad.find(code)
	var action: String = super._key_action(code, bindings)
	if action.is_empty() and index >= 0 and (index >= bindings.size() or bindings[index] == null):
		return key_actions[index]
	return action

func _ready() -> void:
	if not auto_boot:
		return
	var args: PackedStringArray = OS.get_cmdline_user_args()
	var error: String
	if args.is_empty():
		error = boot_portable(OS.get_executable_path().get_base_dir())
	else:
		error = boot_shell(
			args[0] if args.size() > 0 else "",
			args[1] if args.size() > 1 else OS.get_user_data_dir().path_join(title_id),
			args[2] if args.size() > 2 else "",
			args[3] if args.size() > 3 else "",
			args.size() > 4 and args[4] == "1",
		)
	if not error.is_empty():
		push_error("Boot failed: " + error)
