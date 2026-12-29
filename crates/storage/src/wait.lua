local queue, expiry, sequence = KEYS[1], KEYS[2], KEYS[3]
local action, member = ARGV[1], ARGV[2]
local time = redis.call('time')
local now = time[1] * 1000 + math.floor(time[2] / 1000)
for _, id in ipairs(redis.call('zrangebyscore', expiry, '-inf', now)) do
  redis.call('zrem', queue, id)
  redis.call('zrem', expiry, id)
end
if action == 'join' then
  if redis.call('zscore', queue, member) then return 1 end
  if redis.call('zcard', queue) >= 256 then return 0 end
  redis.call('zadd', queue, redis.call('incr',sequence), member)
  redis.call('zadd', expiry, now + tonumber(ARGV[3]), member)
  for _, key in ipairs(KEYS) do redis.call('expire',key,120) end
  return 1
end
if action ~= 'wake' then
  redis.call('zrem', queue, member)
  redis.call('zrem', expiry, member)
end
local head = redis.call('zrange',queue,0,0)[1]
if head then redis.call('publish','nextapi.wake',head) end
return 1
