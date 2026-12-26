local STEP = 60
local SAMPLES = 10
local MACHINE_TYPES = {"assembling-machine", "furnace", "rocket-silo", "mining-drill", "lab"}

local STATUS = {}
for name, id in pairs(defines.entity_status) do STATUS[id] = name end

local groups, tracked, sample

local function modules_key(inventory)
  if not inventory then return "" end
  local parts = {}
  for _, m in pairs(inventory.get_contents()) do
    parts[#parts + 1] = m.count .. "x" .. m.name .. "@" .. (m.quality or "normal")
  end
  table.sort(parts)
  return table.concat(parts, ",")
end

local function beacons_key(entity)
  local ok, beacons = pcall(entity.get_beacons)
  if not ok or not beacons then return "" end
  local counts, keys = {}, {}
  for _, b in pairs(beacons) do
    local key = b.name .. "@" .. b.quality.name .. "[" .. modules_key(b.get_module_inventory()) .. "]"
    if not counts[key] then keys[#keys + 1] = key end
    counts[key] = (counts[key] or 0) + 1
  end
  table.sort(keys)
  for i, key in ipairs(keys) do keys[i] = counts[key] .. "x" .. key end
  return table.concat(keys, ";")
end

local function current_recipe(entity)
  if entity.type == "mining-drill" then
    return entity.mining_target and ("mine:" .. entity.mining_target.name) or ""
  end
  if entity.type == "lab" then return "" end
  local recipe = entity.get_recipe()
  if recipe then return recipe.name end
  if entity.type == "furnace" then
    local previous = entity.previous_recipe
    local name = previous and previous.name
    if name then return type(name) == "string" and name or name.name end
  end
  return ""
end

local function field_yield(entity)
  local target = entity.type == "mining-drill" and entity.mining_target
  if not target or not target.prototype.infinite_resource then return 1 end
  return target.amount / target.prototype.normal_resource_amount
end

local function collect()
  groups, tracked = {}, {}
  local index = {}
  for _, surface in pairs(game.surfaces) do
    for _, e in pairs(surface.find_entities_filtered{type = MACHINE_TYPES, force = "player"}) do
      local recipe = current_recipe(e)
      local modules = modules_key(e.get_module_inventory())
      local beacons = beacons_key(e)
      local key = table.concat({surface.name, e.name, e.quality.name, recipe, modules, beacons}, "|")
      local g = index[key]
      if not g then
        g = {surface = surface.name, machine = e.name, kind = e.type, quality = e.quality.name,
             recipe = recipe, modules = modules, beacons = beacons, count = 0, speed = 0,
             productivity = 0, yield = 0, statuses = {}}
        index[key] = g
        groups[#groups + 1] = g
      end
      g.count = g.count + 1
      if e.type == "mining-drill" or e.type == "lab" then
        g.speed = g.speed + 1 + e.speed_bonus
      else
        g.speed = g.speed + e.crafting_speed
      end
      -- The engine leaves the recipe bonus from research out of this value.
      g.productivity = g.productivity + e.productivity_bonus
      g.yield = g.yield + field_yield(e)
      tracked[#tracked + 1] = {e, g}
    end
  end
end

local function sample_statuses()
  for _, t in pairs(tracked) do
    local e, statuses = t[1], t[2].statuses
    if e.valid then
      local s = STATUS[e.status] or "unknown"
      statuses[s] = (statuses[s] or 0) + 1
    end
  end
end

local function flows(stats, precision)
  local out = {}
  local function add(category, field, counts)
    for name, total in pairs(counts) do
      local row = out[name] or {made = 0, used = 0, made_total = 0, used_total = 0}
      row[field] = stats.get_flow_count{name = name, category = category, precision_index = precision, count = false}
      row[field .. "_total"] = total
      out[name] = row
    end
  end
  add("input", "made", stats.input_counts)
  add("output", "used", stats.output_counts)
  return out
end

local function power(surface)
  local seen, input, output = {}, {}, {}
  local function add(stats)
    for name, row in pairs(flows(stats, defines.flow_precision_index.one_minute)) do
      input[name] = (input[name] or 0) + row.made
      output[name] = (output[name] or 0) + row.used
    end
  end
  for _, pole in pairs(surface.find_entities_filtered{type = "electric-pole", force = "player"}) do
    local id = pole.electric_network_id
    if id and not seen[id] then
      seen[id] = true
      add(pole.electric_network_statistics)
    end
  end
  -- Space platforms share a global network without poles.
  if surface.has_global_electric_network then add(surface.global_electric_network_statistics) end
  return {input = input, output = output}
end

local function buildings(surface)
  local count = {}
  for _, e in pairs(surface.find_entities_filtered{force = "player"}) do
    if e.prototype.is_building and e.type ~= "entity-ghost" then
      count[e.name] = (count[e.name] or 0) + 1
    end
  end
  return count
end

local function write_titles(out)
  local function line(kind, name, title)
    helpers.write_file("fac-titles.txt", {"", kind, ":", name, "\t", {"?", title, name}, "\n"}, true)
  end
  for _, surface in pairs(game.surfaces) do
    if surface.planet then line("surface", surface.name, surface.planet.prototype.localised_name) end
  end
  local built = {}
  for _, surface in pairs(out.surfaces) do
    for name in pairs(surface.buildings) do built[name] = true end
  end
  for name in pairs(built) do line("entity", name, prototypes.entity[name].localised_name) end
  local used = {}
  for _, g in pairs(groups) do
    for status in pairs(g.statuses) do used[status] = true end
  end
  for status in pairs(used) do line("status", status, {"entity-status." .. status:gsub("_", "-")}) end
  local current = game.forces.player.current_research
  if current then line("technology", current.name, current.localised_name) end
end

local function write()
  local force = game.forces.player
  local ten_minutes = defines.flow_precision_index.ten_minutes
  local out = {tick = game.tick, samples = SAMPLES, groups = groups, surfaces = {},
               rockets = force.rockets_launched}
  for _, surface in pairs(game.surfaces) do
    out.surfaces[#out.surfaces + 1] = {
      name = surface.name,
      platform = surface.platform and surface.platform.name or nil,
      evolution = game.forces.enemy.get_evolution_factor(surface),
      items = flows(force.get_item_production_statistics(surface), ten_minutes),
      fluids = flows(force.get_fluid_production_statistics(surface), ten_minutes),
      power = power(surface),
      buildings = buildings(surface),
    }
  end
  local done, total = 0, 0
  for _, t in pairs(force.technologies) do
    if t.enabled and not t.prototype.hidden then
      total = total + 1
      if t.researched then done = done + 1 end
    end
  end
  local current = force.current_research
  out.research = {done = done, total = total}
  if current then
    out.research.current = current.name
    out.research.level = current.level
    out.research.progress = force.research_progress
  end
  out.bonuses = {mining = force.mining_drill_productivity_bonus, inserter = force.inserter_stack_size_bonus,
                 bulk_inserter = force.bulk_inserter_capacity_bonus, recipes = {}}
  out.lab = {speed = force.laboratory_speed_modifier, productivity = force.laboratory_productivity_bonus}
  for name, recipe in pairs(force.recipes) do
    if recipe.productivity_bonus > 0 then out.bonuses.recipes[name] = recipe.productivity_bonus end
  end
  helpers.write_file("fac-save.json", helpers.table_to_json(out))
  write_titles(out)
end

script.on_nth_tick(STEP, function()
  if sample == SAMPLES then return end
  if not sample then collect() end
  sample = (sample or 0) + 1
  sample_statuses()
  if sample == SAMPLES then write() end
end)
