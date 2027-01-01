class_name BlueprintData
extends RefCounted

static func number(value: Variant) -> float:
	var n: float = value
	return n

static func integer(value: Variant) -> int:
	return int(number(value))

static func flag(value: Variant) -> bool:
	var b: bool = value
	return b

static func dict(value: Variant) -> Dictionary:
	var d: Dictionary = value
	return d

static func array(value: Variant) -> Array:
	var a: Array = value
	return a
