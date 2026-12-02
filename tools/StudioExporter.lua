--[[
	RecoilSim - Studio exporter
	===========================
	Re-exports every gun, attachment and attachment set from the open place and
	sends it to RecoilSim on this computer.

	Normally you don't open this file yourself: UpdateProd.bat / UpdateTest.bat
	fill in TARGET and PORT below, copy the result to your clipboard and wait for
	it. If you run it by hand, start RecoilSim (or one of the Update .bat files)
	first and set PORT to the port it printed.

	How to use:
	  1. Open the place in Roblox Studio (Edit mode is fine, no need to press Play).
	     UpdateProd.bat -> the live game's place. UpdateTest.bat -> the test place.
	  2. View > Command Bar, paste this whole script and press Enter.
	  3. Watch the Output window until it says "RecoilSim import complete".

	TARGET = "prod": guns and attachments from Content.ProductionContent.
	TARGET = "test": the same, with Content.TestContent laid over it (test-place
	                 guns, attachments and attachment sets replace production ones
	                 with the same name, and test-only ones are added).

	The script only READS your place. It switches HttpService.HttpEnabled on just
	long enough to talk to 127.0.0.1 and restores the previous value afterwards.

	The game's place files no longer ship its client modules (SetFunctions,
	LuaUtils...), so the attachment-set logic is rebuilt here: sets are merged in
	attachmentSetOrder, then the gun's own modify / modifyall / modifyallexcept /
	modifylist operations are applied. Names starting with "_" are lists from
	AttachmentDataSets. Modifiers coming from sets get priority 1 unless they
	have their own, like the game's.
]]

local TARGET = "prod" -- "prod" or "test" (filled in by the Update .bat files)
local PORT = 8765 -- filled in by the Update .bat files
local CHUNK = 900000

local HttpService = game:GetService("HttpService")
local ContentFolder = game:GetService("ReplicatedStorage"):WaitForChild("Content")
local PC = ContentFolder:WaitForChild("ProductionContent")
local TC = ContentFolder:FindFirstChild("TestContent")

-- Content roots, lowest priority first: later roots replace earlier entries
local ROOTS = { PC }
if TARGET == "test" then
	if not TC then error("[RecoilSim] This place has no Content.TestContent - is it the test place?") end
	table.insert(ROOTS, TC)
end

-- ------------------------------------------------------------------ module loader
-- Content modules are loaded from their source (require() on them is refused
-- from the command bar). They are decompiled tables that only use script.Name.
local cache = {}
local baseEnv = getfenv(1)

-- Some decompiled modules (PKP-B, REAPR...) declare more than the 200 locals a
-- Luau function may have. Their locals are turned into variables of the
-- module's own environment instead, which behaves the same for this
-- straight-line table-building code.
local function delocalise(src)
	local out = {}
	for line in string.gmatch(src .. "\n", "(.-)\n") do
		local indent, rest = string.match(line, "^(%s*)local%s+(.*)$")
		if rest and not string.match(rest, "^function%s") then
			if string.find(rest, "=", 1, true) then
				line = indent .. rest
			else
				-- "local a, b" with no value
				local names = {}
				for n in string.gmatch(rest, "[%w_]+") do table.insert(names, n) end
				local nils = {}
				for _ in names do table.insert(nils, "nil") end
				line = indent .. table.concat(names, ", ") .. " = " .. table.concat(nils, ", ")
			end
		elseif rest then
			line = indent .. rest -- "local function f" -> "function f"
		end
		table.insert(out, line)
	end
	return table.concat(out, "\n")
end

-- Places saved with UltimateSaveInstance's "Velocity" decompiler (v1.0.3) can't be
-- used: it reuses variables in the wrong order, so values are lost, e.g.
--     local v7 = {600, 1800, 600}  v7 = {true, 2, 1}  v7 = {0, 0.2, 0}
--     firerate = v7, firemodes = v7, firemodestability = v7   -- all {0, 0.2, 0}
-- (and it leaves out commas, so most modules don't even compile).
do
	local sample = PC:FindFirstChild("WeaponDatabase")
	for _, cls in (sample and sample:GetChildren() or {}) do
		for _, wf in cls:GetChildren() do
			local m = wf:FindFirstChild(wf.Name)
			if m and m:IsA("LuaSourceContainer") and string.find(string.sub(m.Source, 1, 400), "Velocity decompiler", 1, true) then
				error("[RecoilSim] This copy of the place was decompiled by the Velocity decompiler, which scrambles the gun data "
					.. "(stats get overwritten by other values). Save the place again with a different decompiler and export that. "
					.. "Nothing was sent.")
			end
			break
		end
	end
end

local function loadModule(inst)
	if cache[inst] ~= nil then return cache[inst] end
	local f, err = loadstring(inst.Source, inst.Name)
	if not f and string.find(tostring(err), "Out of local registers", 1, true) then
		f, err = loadstring(delocalise(inst.Source), inst.Name)
	end
	if not f then error("compile " .. inst:GetFullName() .. ": " .. tostring(err)) end
	setfenv(f, setmetatable({ script = inst, shared = {} }, { __index = baseEnv }))
	local r = f()
	cache[inst] = r
	return r
end

local function deepCopy(v, seen)
	if type(v) ~= "table" then return v end
	seen = seen or {}
	if seen[v] then return seen[v] end
	local c = {}
	seen[v] = c
	for k, x in pairs(v) do c[deepCopy(k, seen)] = deepCopy(x, seen) end
	return c
end

-- ------------------------------------------------------------------ serialiser
local SKIP = { animations = true, animationmods = true }
local function ser(v, depth)
	depth = depth or 0
	local t = typeof(v)
	if t == "number" then
		if v ~= v then return nil end
		if v == math.huge then return 1e300 elseif v == -math.huge then return -1e300 end
		return v
	elseif t == "string" or t == "boolean" then
		return v
	elseif t == "Vector3" then
		return { __v3 = { v.X, v.Y, v.Z } }
	elseif t == "Vector2" then
		return { __v2 = { v.X, v.Y } }
	elseif t == "CFrame" then
		local c = { v:GetComponents() }
		for i = 1, 12 do c[i] = math.round(c[i] * 1e5) / 1e5 end
		return { __cf = c }
	elseif t == "Color3" then
		return { __c3 = { v.R, v.G, v.B } }
	elseif t == "function" then
		return { __func = true }
	elseif t == "table" then
		if depth > 40 then return "__deep" end
		local n = #v
		local count = 0
		for _ in pairs(v) do count += 1 end
		if count == n then
			if n == 0 then return { __empty = true } end
			local arr = {}
			for i = 1, n do
				local s = ser(v[i], depth + 1)
				if s == nil then s = "__nil" end
				arr[i] = s
			end
			return arr
		end
		local obj = {}
		for k, val in pairs(v) do
			local key = type(k) == "number" and ("#" .. tostring(k)) or tostring(k)
			if not (depth == 0 and SKIP[key]) then
				local s = ser(val, depth + 1)
				if s ~= nil then obj[key] = s end
			end
		end
		return obj
	end
	return "__" .. t
end

local FIELD_SKIP = { attachmentModifiers = true, info = true }
local function fieldsOf(tbl)
	local out = {}
	for k, v in pairs(tbl) do
		if type(k) == "string" and not FIELD_SKIP[k] then
			local sv = ser(v, 1)
			if sv ~= nil then out[k] = sv end
		end
	end
	return out
end

local function animTimes(anims)
	local out = {}
	if type(anims) ~= "table" then return out end
	for name, a in pairs(anims) do
		if type(a) == "table" then
			local ds = 0
			for _, step in next, a do
				if type(step) == "table" and step.delay then ds += step.delay end
			end
			out[name] = { ts = a.timescale or 0.5, rt = a.resettime or 0.5, ds = ds }
		end
	end
	return out
end

-- ------------------------------------------------------------------ content index
print(string.format("[RecoilSim] Exporting %s content from %s...", TARGET, game.Name))

-- named attachment lists (_allChokes, _allIronSights...)
local DataSets = {}
for _, root in ROOTS do
	local m = root:FindFirstChild("AttachmentDataSets")
	if m and m:IsA("ModuleScript") then
		local ok, d = pcall(loadModule, m)
		if ok and type(d) == "table" then
			for k, v in pairs(d) do DataSets[k] = v end
		else
			warn("[RecoilSim] AttachmentDataSets failed:", d)
		end
	end
end

-- attachment set modules by name (later roots win; production place also falls
-- back to TestContent for sets it doesn't have, as before)
local setModules = {}
local function collectSets(root, override)
	local db = root:FindFirstChild("AttachmentDatabase")
	local sets = db and db:FindFirstChild("Sets")
	if not sets then return end
	for _, folder in sets:GetChildren() do
		for _, m in folder:GetChildren() do
			if m:IsA("ModuleScript") and (override or not setModules[m.Name]) then setModules[m.Name] = m end
		end
	end
end
for _, root in ROOTS do collectSets(root, true) end
if TARGET == "prod" and TC then collectSets(TC, false) end

-- attachment folders by name: { folder, category }
local attFolders, attOrder = {}, {}
for _, root in ROOTS do
	local db = root:FindFirstChild("AttachmentDatabase")
	local cats = db and db:FindFirstChild("Categories")
	if cats then
		for _, cat in cats:GetChildren() do
			for _, af in cat:GetChildren() do
				if not attFolders[af.Name] then table.insert(attOrder, af.Name) end
				attFolders[af.Name] = { folder = af, category = cat.Name, prev = attFolders[af.Name] }
			end
		end
	end
end

-- weapon folders by name: { folder, class }
local weaponFolders, weaponOrder = {}, {}
for _, root in ROOTS do
	local db = root:FindFirstChild("WeaponDatabase")
	if db then
		for _, classFolder in db:GetChildren() do
			for _, wf in classFolder:GetChildren() do
				if wf:FindFirstChild(wf.Name) then
					if not weaponFolders[wf.Name] then table.insert(weaponOrder, wf.Name) end
					weaponFolders[wf.Name] = { folder = wf, class = classFolder.Name, prev = weaponFolders[wf.Name] }
				end
			end
		end
	end
end

-- ------------------------------------------------------------------ attachment sets
local SLOTS = { "Optics", "Barrel", "Underbarrel", "Other", "Ammo" }

local function expandNames(names, out)
	out = out or {}
	if type(names) == "table" then
		for _, n in names do expandNames(n, out) end
	elseif type(names) == "string" then
		local list = string.sub(names, 1, 1) == "_" and DataSets[names]
		if type(list) == "table" then
			for _, n in list do expandNames(n, out) end
		else
			out[names] = true
		end
	end
	return out
end

-- merge one set / modify entry into the gun's entry for an attachment
local mergedFrom = setmetatable({}, { __mode = "k" })
local function mergeEntry(dst, src)
	if type(src) ~= "table" then return end
	for k, v in pairs(src) do
		if k == "attachmentModifiers" then
			if type(v) == "table" then
				dst.attachmentModifiers = dst.attachmentModifiers or {}
				for mtype, list in pairs(v) do
					if type(list) == "table" then
						local bucket = dst.attachmentModifiers[mtype] or {}
						dst.attachmentModifiers[mtype] = bucket
						for _, m in ipairs(list) do
							-- the same modifier table merged twice (e.g. one table used by
							-- two operations on the same attachment) only counts once
							local seen = mergedFrom[bucket]
							if not seen then seen = {}; mergedFrom[bucket] = seen end
							if not seen[m] then
								seen[m] = true
								local c = deepCopy(m)
								if type(c) == "table" and c.priority == nil then c.priority = 1 end
								table.insert(bucket, c)
							end
						end
					end
				end
			end
		else
			dst[k] = deepCopy(v)
		end
	end
end

local OPS = {}
local function apply(so, slot, name, entry, create)
	so[slot] = so[slot] or {}
	if entry == "remove" then
		so[slot][name] = nil
	elseif type(entry) == "table" and (create or so[slot][name]) then
		so[slot][name] = so[slot][name] or {}
		mergeEntry(so[slot][name], entry)
	end
end
-- A single attachment name adds the attachment if the gun doesn't have it yet;
-- a list ({ ... } or a "_named" list) only changes the ones it already has.
function OPS.modify(so, slot, names, entry)
	local create = type(names) == "string" and string.sub(names, 1, 1) ~= "_"
	for name in expandNames(names) do apply(so, slot, name, entry, create) end
end
function OPS.modifyall(so, slot, entry)
	local names = {}
	for name in so[slot] or {} do table.insert(names, name) end
	for _, name in names do apply(so, slot, name, entry) end
end
function OPS.modifyallexcept(so, slot, names, entry)
	local skip = expandNames(names)
	local list = {}
	for name in so[slot] or {} do
		if not skip[name] then table.insert(list, name) end
	end
	for _, name in list do apply(so, slot, name, entry) end
end
function OPS.modifylist(so, slot, list)
	for names, entry in pairs(list or {}) do OPS.modify(so, slot, names, entry) end
end

local unknownOps = {}
local function runOps(so, ops)
	for _, op in ops or {} do
		local fn = type(op) == "table" and OPS[op[1]]
		if fn then
			fn(so, unpack(op, 2))
		elseif type(op) == "table" then
			unknownOps[tostring(op[1])] = true
		end
	end
end

-- A set module returns { entries, operations }: its entries are merged into
-- what the earlier sets gave, then its operations run.
local function buildSets(order)
	local so = {}
	for _, slot in SLOTS do so[slot] = {} end
	for _, sn in order or {} do
		local sm = setModules[sn]
		if sm then
			local s = loadModule(sm)
			local entries, ops = s, nil
			if type(s[1]) == "table" then entries, ops = s[1], s[2] end
			for _, slot in SLOTS do
				for an, entry in pairs(entries[slot] or {}) do
					OPS.modify(so, slot, an, entry)
				end
			end
			runOps(so, ops)
		else
			warn("[RecoilSim] missing attachment set", sn)
		end
	end
	return so
end

-- ------------------------------------------------------------------ export
local attachments, attCount = {}, 0
for _, name in attOrder do
	local rec = attFolders[name]
	local m = rec.folder:FindFirstChild("AttachmentData")
	if m and m:IsA("ModuleScript") then
		local ok, d = pcall(loadModule, m)
		if ok and type(d) == "table" then
			attachments[name] = { category = rec.category, displayname = d.displayname, info = d.info, mods = ser(d.attachmentModifiers or {}, 1), fields = fieldsOf(d) }
			attCount += 1
		else
			warn("[RecoilSim] attachment failed:", name, d)
		end
	end
end

local weapons, wCount = {}, 0
for _, name in weaponOrder do
	local rec = weaponFolders[name]
	local m = rec.folder:FindFirstChild(name)
	local ok, d = pcall(loadModule, m)
	if ok and type(d) == "table" and d.recoil and d.damageGraph then
		local ok2, res = pcall(function()
			local base = deepCopy(d)
			local attSet = {}
			local so = buildSets(d.attachmentSetOrder)
			runOps(so, d.attachmentModifiers)
			for _, slot in SLOTS do
				attSet[slot] = {}
				for an, entry in pairs(so[slot] or {}) do
					attSet[slot][an] = { mods = ser(entry.attachmentModifiers or {}, 1), displayname = entry.displayname, fields = fieldsOf(entry) }
				end
			end
			base.attachmentModifiers = nil
			base.attachmentSetOrder = nil
			return { class = rec.class, data = ser(base, 0), attachments = attSet, anims = animTimes(d.animations) }
		end)
		if ok2 then
			weapons[name] = res
			wCount += 1
		else
			warn("[RecoilSim] weapon failed:", name, res)
		end
	elseif not ok then
		warn("[RecoilSim] weapon failed:", name, d)
	end
end
for op in unknownOps do warn("[RecoilSim] unknown attachment operation (ignored):", op) end

-- ------------------------------------------------------------------ 3D models
-- Part layouts of every gun and attachment model (positions, sizes, colours,
-- shapes). Mesh shapes are only readable for meshes your account is allowed to
-- edit; for those the real triangles are exported too, otherwise the viewer
-- draws each mesh part as its bounding box.
print("[RecoilSim] Exporting 3D models...")
local AssetService = game:GetService("AssetService")
local TRY_REAL_MESHES = true
local meshes, meshDenied, meshTried = {}, 0, 0
local function r4(x) return math.round(x * 1e4) / 1e4 end
local function exportMesh(mp)
	if not TRY_REAL_MESHES or meshes[mp.MeshId] ~= nil then return end
	meshTried += 1
	local ok, em = pcall(function()
		return AssetService:CreateEditableMeshAsync(Content.fromUri(mp.MeshId))
	end)
	if not ok then
		meshes[mp.MeshId] = false
		meshDenied += 1
		if meshDenied >= 8 and meshDenied == meshTried then
			TRY_REAL_MESHES = false
			print("[RecoilSim] Mesh shapes aren't readable with this account, using part boxes instead")
		end
		return
	end
	local verts, faces, index = {}, {}, {}
	for _, vid in em:GetVertices() do
		local p = em:GetPosition(vid)
		index[vid] = #verts / 3
		table.insert(verts, r4(p.X)); table.insert(verts, r4(p.Y)); table.insert(verts, r4(p.Z))
	end
	for _, fid in em:GetFaces() do
		local fv = em:GetFaceVertices(fid)
		if #fv == 3 then
			table.insert(faces, index[fv[1]]); table.insert(faces, index[fv[2]]); table.insert(faces, index[fv[3]])
		end
	end
	local size = mp.MeshSize
	meshes[mp.MeshId] = { v = verts, f = faces, size = { r4(size.X), r4(size.Y), r4(size.Z) } }
	em:Destroy()
end
local KIND = { Part = "P", MeshPart = "M", UnionOperation = "U", WedgePart = "W", CornerWedgePart = "C", TrussPart = "T" }
local function serPart(p)
	local c = { p.CFrame:GetComponents() }
	for i = 1, 12 do c[i] = r4(c[i]) end
	local col = p.Color
	local rec = {
		n = p.Name,
		k = KIND[p.ClassName] or "P",
		cf = c,
		s = { r4(p.Size.X), r4(p.Size.Y), r4(p.Size.Z) },
		c = string.format("%02x%02x%02x", math.round(col.R * 255), math.round(col.G * 255), math.round(col.B * 255)),
		m = p.Material.Name,
	}
	if p.Transparency > 0 then rec.t = r4(p.Transparency) end
	if p:IsA("Part") then rec.sh = p.Shape.Name end
	if p:IsA("MeshPart") then
		rec.mid = p.MeshId
		exportMesh(p)
	end
	local sm = p:FindFirstChildOfClass("SpecialMesh")
	if sm then rec.sm = { t = sm.MeshType.Name, s = { r4(sm.Scale.X), r4(sm.Scale.Y), r4(sm.Scale.Z) }, o = { r4(sm.Offset.X), r4(sm.Offset.Y), r4(sm.Offset.Z) } } end
	local bm = p:FindFirstChildOfClass("BlockMesh") or p:FindFirstChildOfClass("CylinderMesh")
	if bm then rec.bm = { t = bm.ClassName, s = { r4(bm.Scale.X), r4(bm.Scale.Y), r4(bm.Scale.Z) } } end
	return rec
end
local function serModel(model, skip)
	local parts = {}
	for _, d in model:GetDescendants() do
		if d:IsA("BasePart") and not (skip and d:IsDescendantOf(skip)) then
			table.insert(parts, serPart(d))
		end
	end
	return parts
end

local weaponModels, nWeaponModels = {}, 0
for i, name in weaponOrder do
	if weapons[name] then
		-- a test-place gun without its own model uses the production one
		local rec, main = weaponFolders[name], nil
		while rec and not main do
			main = rec.folder:FindFirstChild(name .. " Main")
			rec = rec.prev
		end
		if main then
			local nodesFolder = main:FindFirstChild("MenuNodes")
			local nodes = {}
			if nodesFolder then
				for _, n in nodesFolder:GetDescendants() do
					if n:IsA("BasePart") then nodes[n.Name] = serPart(n) end
				end
			end
			weaponModels[name] = { parts = serModel(main, nodesFolder), nodes = nodes }
			nWeaponModels += 1
		end
	end
	if i % 20 == 0 then task.wait() end
end

local attachmentModels, nAttModels = {}, 0
for i, name in attOrder do
	local rec, folder = attFolders[name], nil
	while rec and not folder do
		folder = rec.folder:FindFirstChild("Models")
		rec = rec.prev
	end
	if folder then
		local models = {}
		for _, m in folder:GetChildren() do
			models[m.Name] = serModel(m)
		end
		attachmentModels[name] = models
		nAttModels += 1
	end
	if i % 40 == 0 then task.wait() end
end
local sharedModels = {}
for _, root in ROOTS do
	local db = root:FindFirstChild("AttachmentDatabase")
	local sharedFolder = db and db:FindFirstChild("SharedModels")
	if sharedFolder then
		for _, d in sharedFolder:GetDescendants() do
			if d:IsA("Model") then
				local par = d.Parent
				while par ~= sharedFolder and par:IsA("Folder") do par = par.Parent end
				if par == sharedFolder then sharedModels[d.Name] = serModel(d) end
			end
		end
	end
	task.wait()
end
local meshCount = 0
local realMeshes = {}
for id, m in meshes do if m then realMeshes[id] = m; meshCount += 1 end end
print(string.format("[RecoilSim] models: %d guns, %d attachments, %d real meshes", nWeaponModels, nAttModels, meshCount))

local json = HttpService:JSONEncode({
	models = { weapons = weaponModels, attachments = attachmentModels, shared = sharedModels, meshes = realMeshes },
	version = 2,
	target = TARGET,
	exportedAt = os.date("!%Y-%m-%dT%H:%M:%SZ"),
	source = game.Name,
	weapons = weapons,
	attachments = attachments,
})
print(string.format("[RecoilSim] %d guns, %d attachments, %.1f MB - sending to localhost:%d", wCount, attCount, #json / 1e6, PORT))

-- ------------------------------------------------------------------ send
local wasEnabled = HttpService.HttpEnabled
pcall(function() HttpService.HttpEnabled = true end)
local id = HttpService:GenerateGUID(false)
local total = math.ceil(#json / CHUNK)
local okAll = true
for part = 1, total do
	local body = string.sub(json, (part - 1) * CHUNK + 1, part * CHUNK)
	local ok, resp = pcall(function()
		return HttpService:RequestAsync({
			Url = string.format("http://127.0.0.1:%d/api/import?part=%d&total=%d&id=%s&target=%s", PORT, part, total, id, TARGET),
			Method = "POST",
			Headers = { ["Content-Type"] = "text/plain" },
			Body = body,
		})
	end)
	if not ok or not resp.Success then
		okAll = false
		warn("[RecoilSim] upload failed on part", part, ok and resp.StatusCode or resp)
		warn("[RecoilSim] Is the Update window (or RecoilSim) still open? Check the port it printed.")
		break
	end
end
pcall(function() HttpService.HttpEnabled = wasEnabled end)
if okAll then
	print(string.format("[RecoilSim] import complete (%s) - RecoilSim picks it up on its own", TARGET))
end
