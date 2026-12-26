function love.conf(t)
  t.identity = "harbour-catch"
  t.window.width, t.window.height = 320, 148
  t.modules.joystick, t.modules.physics, t.modules.video = false, false, false
end
