;; A plugin written by hand in WebAssembly text, from wit/plugin.wit alone: the second
;; language the interface is proven with (IOF-196). It has nothing of the Rust crate. It
;; declares its needs in a custom section of its own, imports nothing, shows the status
;; line `wat: ran`, denies every change, answers every action with `{}`, leaves every
;; device's values unchanged, takes every value of an attachment and has a guide.
(component
  (core module $plugin
    (memory (export "memory") 2)
    (global $next (mut i32) (i32.const 4096))
    (func (export "realloc") (param $old i32) (param $size i32) (param $align i32) (param $new i32)
      (result i32)
      (local $at i32)
      (local.set $at
        (i32.and
          (i32.add (global.get $next) (i32.sub (local.get $align) (i32.const 1)))
          (i32.sub (i32.const 0) (local.get $align))))
      (global.set $next (i32.add (local.get $at) (local.get $new)))
      (local.get $at))

    (data (i32.const 16) "A plugin written in WebAssembly text")
    (data (i32.const 64) "wat")
    (data (i32.const 72) "ran")
    (data (i32.const 80) "denied by the text plugin")
    ;; description: the summary at 16, 36 bytes, no settings or actions, some(the guide
    ;; at 400, 79 bytes) and no attachments.
    (data (i32.const 320) "\10\00\00\00\24\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\01\00\00\00\90\01\00\00\4f\00\00\00\00\00\00\00\00\00\00\00")
    (data (i32.const 400) "# The text plugin\n\nWritten by hand in WebAssembly text, it denies every change.")
    ;; ok.
    (data (i32.const 160) "\00\00\00\00\00\00\00\00\00\00\00\00")
    ;; ok(deny(the 25 bytes at 80)).
    (data (i32.const 192) "\00\00\00\00\01\00\00\00\50\00\00\00\19\00\00\00")
    ;; ok("{}"), the answer to an action, with its text at 256.
    (data (i32.const 256) "{}")
    (data (i32.const 272) "\00\00\00\00\00\01\00\00\02\00\00\00")
    ;; ok(unchanged), the answer to a field source's question.
    (data (i32.const 288) "\00\00\00\00\01\00\00\00\00\00\00\00\00\00\00\00")
    ;; one status line, at 240.
    (data (i32.const 224) "\f0\00\00\00\01\00\00\00")
    (data (i32.const 240) "\40\00\00\00\03\00\00\00\48\00\00\00\03\00\00\00")

    (func (export "describe") (result i32) (i32.const 320))
    (func (export "start") (result i32) (i32.const 160))
    (func (export "on-event") (param i32 i32) (result i32) (i32.const 160))
    (func (export "on-timer") (param i32 i32) (result i32) (i32.const 160))
    (func (export "decide") (param i32 i32) (result i32) (i32.const 192))
    (func (export "act") (param i32 i32) (result i32) (i32.const 272))
    (func (export "supply") (param i32 i32) (result i32) (i32.const 288))
    (func (export "check-attachment") (param i32 i32) (result i32) (i32.const 160))
    (func (export "status") (result i32) (i32.const 224)))

  (core instance $core (instantiate $plugin))
  (alias core export $core "memory" (core memory $memory))
  (alias core export $core "realloc" (core func $realloc))

  (type $setting-kind-type (enum "text" "number" "boolean"))
  (export $setting-kind "setting-kind" (type $setting-kind-type))
  (type $setting-type
    (record (field "name" string) (field "description" string) (field "kind" $setting-kind)))
  (export $setting "setting" (type $setting-type))
  (type $access-type (enum "reading" "setting-a-flag" "managing-groups"))
  (export $access "access" (type $access-type))
  (type $placement-type (enum "project" "flag"))
  (export $placement "placement" (type $placement-type))
  (type $action-type
    (record (field "name" string) (field "description" string) (field "needs" $access)
      (field "applies-to" $placement) (field "input" string) (field "result" string)
      (field "changes" bool)))
  (export $action "action" (type $action-type))
  (type $attachment-type
    (record (field "name" string) (field "title" string) (field "schema" string)))
  (export $attachment "attachment" (type $attachment-type))
  (type $description-type
    (record (field "summary" string) (field "settings" (list $setting))
      (field "actions" (list $action)) (field "guide" (option string))
      (field "attachments" (list $attachment))))
  (export $description "description" (type $description-type))
  (type $status-line-type (record (field "label" string) (field "value" string)))
  (export $status-line "status-line" (type $status-line-type))
  (type $decision-type (variant (case "allow") (case "deny" string)))
  (export $decision "decision" (type $decision-type))
  (type $supplied-type
    (variant (case "values" (list (tuple string string))) (case "unchanged")))
  (export $supplied "supplied" (type $supplied-type))

  (func (export "describe") (result $description)
    (canon lift (core func $core "describe") (memory $memory)))
  (func (export "start") (result (result (error string)))
    (canon lift (core func $core "start") (memory $memory)))
  (func (export "on-event") (param "event" string) (result (result (error string)))
    (canon lift (core func $core "on-event") (memory $memory) (realloc $realloc)))
  (func (export "on-timer") (param "name" string) (result (result (error string)))
    (canon lift (core func $core "on-timer") (memory $memory) (realloc $realloc)))
  (func (export "decide") (param "question" string) (result (result $decision (error string)))
    (canon lift (core func $core "decide") (memory $memory) (realloc $realloc)))
  (func (export "act") (param "request" string) (result (result string (error string)))
    (canon lift (core func $core "act") (memory $memory) (realloc $realloc)))
  (func (export "supply") (param "question" string) (result (result $supplied (error string)))
    (canon lift (core func $core "supply") (memory $memory) (realloc $realloc)))
  (func (export "check-attachment") (param "request" string) (result (result (error string)))
    (canon lift (core func $core "check-attachment") (memory $memory) (realloc $realloc)))
  (func (export "status") (result (list $status-line))
    (canon lift (core func $core "status") (memory $memory)))
  ;; What it needs, as the section "iof:plugin-needs" holds it.
  (@custom "iof:plugin-needs" "{\"name\":\"example\",\"interface\":\"0.7.0\",\"memory_bytes\":1048576,\"call_timeout_ms\":1000}"))
