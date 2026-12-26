-- Harbour Catch: a small game made to try LÖVE in a Harbour window (keys, pointer, sound).
-- Catch the falling crates with the boat. Arrows or A/D move, Space sounds the horn,
-- M turns sound off and on, R starts again. A click sends the boat there.
local W, H = 320, 148
local boat, target, crates, score, lost, wait, muted, sounds, last, over

-- A short square-wave note, made here so the game has no sound files.
local function note(hz, seconds)
  local rate = 22050
  local n = math.floor(rate * seconds)
  local data = love.sound.newSoundData(n, rate, 16, 1)
  for i = 0, n - 1 do
    local v = (math.floor(i * hz * 2 / rate) % 2 == 0) and 0.25 or -0.25
    data:setSample(i, v * (1 - i / n))
  end
  return love.audio.newSource(data)
end

local function play(name)
  if muted then return end
  local s = sounds[name]
  s:stop()
  last = s:play() and name or (name .. " failed")
end

local function restart()
  boat, target, crates, score, lost, wait, over = W / 2, nil, {}, 0, 0, 0.2, false
end

function love.load()
  love.math.setRandomSeed(7)
  sounds = { catch = note(880, 0.09), miss = note(150, 0.25), horn = note(330, 0.3) }
  muted, last = false, "-"
  restart()
end

function love.update(dt)
  if over then return end
  local dir = 0
  if love.keyboard.isDown("left", "a") then dir = dir - 1 end
  if love.keyboard.isDown("right", "d") then dir = dir + 1 end
  if dir ~= 0 then target = nil end
  if target then
    dir = math.max(-1, math.min(1, (target - boat) / 4))
    if math.abs(target - boat) < 2 then target = nil end
  end
  boat = math.max(20, math.min(W - 20, boat + dir * 140 * dt))
  wait = wait - dt
  if wait <= 0 then
    crates[#crates + 1] = { x = love.math.random(12, W - 12), y = 14 }
    wait = 1.3
  end
  for i = #crates, 1, -1 do
    local c = crates[i]
    c.y = c.y + (45 + score * 3) * dt
    if c.y > H - 22 and math.abs(c.x - boat) < 24 then
      table.remove(crates, i)
      score = score + 1
      play("catch")
    elseif c.y > H then
      table.remove(crates, i)
      lost = lost + 1
      play("miss")
      over = lost >= 5
    end
  end
end

function love.keypressed(key)
  if key == "space" then play("horn") end
  if key == "m" then muted = not muted end
  if key == "r" then restart() end
end

function love.mousepressed(x) target = x end

function love.draw()
  love.graphics.clear(0.05, 0.12, 0.25)
  love.graphics.setColor(0.1, 0.3, 0.55)
  love.graphics.rectangle("fill", 0, H - 12, W, 12)
  love.graphics.setColor(0.95, 0.95, 0.9)
  love.graphics.polygon("fill", boat - 22, H - 20, boat + 22, H - 20, boat + 13, H - 8, boat - 13, H - 8)
  love.graphics.rectangle("fill", boat - 2, H - 34, 3, 14)
  love.graphics.setColor(0.9, 0.65, 0.2)
  for _, c in ipairs(crates) do love.graphics.rectangle("fill", c.x - 6, c.y - 6, 12, 12) end
  love.graphics.setColor(1, 1, 1)
  love.graphics.print("caught " .. score .. "  lost " .. lost .. "/5", 4, 2)
  love.graphics.print(muted and "sound off" or ("sound: " .. last), 214, 2)
  if over then love.graphics.printf("GAME OVER - press R", 0, H / 2 - 8, W, "center") end
end
