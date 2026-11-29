-- Marks the iTerm2 session with a unique id (argument 1) as the one running
-- the session with ledger key argument 2, for find_pane.applescript.
on run argv
  set want to item 1 of argv
  set theKey to item 2 of argv
  tell application "iTerm2"
    repeat with ww in (get windows)
      repeat with tt in (get tabs of ww)
        repeat with ss in (get sessions of tt)
          if (unique ID of ss) is want then
            tell ss to set variable named "user.yoSession" to theKey
            return "ok"
          end if
        end repeat
      end repeat
    end repeat
  end tell
  return "notfound"
end run
