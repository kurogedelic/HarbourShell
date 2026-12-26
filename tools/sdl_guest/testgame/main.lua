-- Shows what reaches a guest: held keys move the square, typed text and clicks are listed.
local x, y, typed, clicks = 150, 60, "", ""
function love.update(dt)
  if love.keyboard.isDown("right") then x = x + 60 * dt end
  if love.keyboard.isDown("left") then x = x - 60 * dt end
end
function love.textinput(t) typed = typed .. t end
function love.mousepressed(mx, my) clicks = mx .. "," .. my end
function love.draw()
  love.graphics.setColor(1, 0.8, 0.2)
  love.graphics.rectangle("fill", x, y, 24, 24)
  love.graphics.setColor(1, 1, 1)
  love.graphics.print("LOVE in Harbour", 8, 8)
  love.graphics.print("arrows move. typed: " .. typed, 8, 26)
  love.graphics.print("click: " .. clicks, 8, 44)
end
