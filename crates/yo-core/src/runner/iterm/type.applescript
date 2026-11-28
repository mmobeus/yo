-- Types keys into the iTerm2 session on a terminal (argument 1), without
-- bringing it forward: first `clear` (argument 2, if any), then `line`
-- (argument 3), then Enter. Prints "typed" or "notfound".
--
-- For quitting a session from outside it (`yo down`), so it doesn't take
-- the person's focus the way focus.applescript does. Each part is written
-- on its own, with a pause: a TUI reads a fast burst of input as a paste,
-- and in a paste Enter is a line break, not Enter. See focus.applescript
-- for why the loops walk `(get windows)`.
on run argv
  set want to item 1 of argv
  set clearKeys to item 2 of argv
  set theLine to item 3 of argv
  tell application "iTerm2"
    repeat with ww in (get windows)
      repeat with tt in (get tabs of ww)
        repeat with ss in (get sessions of tt)
          if (tty of ss) is want then
            if clearKeys is not "" then
              tell ss to write text clearKeys newline no
              delay 0.3
            end if
            tell ss to write text theLine newline no
            delay 0.5
            tell ss to write text (character id 13) newline no
            return "typed"
          end if
        end repeat
      end repeat
    end repeat
  end tell
  return "notfound"
end run
