-- Reopens a session in a pane it ran in before, found by its unique id
-- (argument 1): brings it forward, titles it (argument 2) and files it under
-- its window's marker (argument 3), as open.applescript does a new one, then
-- types the command (argument 4). Prints "ok" or "notfound". Only for a
-- pane yo found idle at its shell. ctrl-c first abandons anything half
-- typed, which the command would otherwise run with: ctrl-u would leave what
-- follows the cursor in bash, a continuation prompt's earlier lines, and vi
-- command mode. Then it waits for the new prompt, since a long line typed
-- while the shell isn't reading yet can be cut off. The command starts with
-- ctrl-u, for keys pressed during that wait (#230).
on run argv
  set want to item 1 of argv
  set winTitle to item 2 of argv
  set marker to item 3 of argv
  set runCmd to item 4 of argv
  tell application "iTerm2"
    repeat with ww in (get windows)
      repeat with tt in (get tabs of ww)
        repeat with ss in (get sessions of tt)
          if (unique ID of ss) is want then
            select ww
            tell tt to select
            tell ss to select
            activate
            tell ss
              set name to winTitle
              set variable named "user.yoWindow" to marker
              set variable named "user.yoTitle" to winTitle
              write text (character id 3) newline no
              delay 1
              write text runCmd
            end tell
            return "ok"
          end if
        end repeat
      end repeat
    end repeat
  end tell
  return "notfound"
end run
