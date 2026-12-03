--[[
	RecoilSim - save checker
	========================
	Checks whether a saved (decompiled) copy of the Phantom Forces test place has
	gun data good enough to update RecoilSim's test place data from, like the
	Nov 27 2026 save. It only READS the place.

	How to use: open the saved place in Roblox Studio (Edit mode), View > Command Bar,
	paste this whole script, press Enter and watch the Output window.

	Every gun, attachment and attachment set script in ReplicatedStorage.Content
	(ProductionContent and TestContent) is loaded from its source and checked:
	  - the script has source, compiles and runs, and gives back a table
	  - no numbered keys where the game has names, e.g. [269] = 0 instead of
	    value = 0 (the decompiler lost the field names)
	  - guns: damage graph points have exactly damage + distance, with distances
	    going up; recoil has only the game's group names, each with x / y / z;
	    fire rate and mag size are numbers
	  - attachment changes: only the game's change types (setters,
	    trueMultipliers...), each with an indexPath and only the game's field names
	Then it prints every script that passed and every one that failed, and why.
	Grenades and melee weapons (no recoil, fire rate or mag size) are skipped, as
	the exporter skips them. Oddities that are in the game's own data, not caused by
	the decompiler (a misspelt change type, a table change without valueIndex), are
	listed as notes and don't fail the save.
]]

local Content = game:GetService("ReplicatedStorage"):WaitForChild("Content")
local ROOTS = {}
for _, n in { "ProductionContent", "TestContent" } do
	local r = Content:FindFirstChild(n)
	if r then table.insert(ROOTS, r) end
end

local RECOIL_GROUPS = {}
for _, g in { "aimCameraBody", "aimCameraBodyRecovery", "aimCameraHead", "aimCameraHeadRecovery", "aimRotation",
	"aimRotationRecovery", "aimTranslation", "aimTranslationRecovery", "hipCameraBody", "hipCameraBodyRecovery",
	"hipCameraHead", "hipCameraHeadRecovery", "hipRotation", "hipRotationRecovery", "hipTranslation",
	"hipTranslationRecovery" } do RECOIL_GROUPS[g] = true end
local MOD_KINDS = { setters = true, tableInserters = true, trueMultipliers = true, tableTrueMultipliers = true,
	tableRemovers = true, relativeMultipliers = true, adders = true, multipliers = true }
local MOD_FIELDS = { indexPath = true, value = true, priority = true, insertIndex = true, absolutePriority = true,
	valueIndex = true, indexList = true, removeIndex = true, overrideIndex = true }
local OPS = { modify = true, modifyall = true, modifyallexcept = true, modifylist = true }

-- ------------------------------------------------------------------ loading
local baseEnv = getfenv(1)
local function delocalise(src)
	local out = {}
	for line in string.gmatch(src .. "\n", "(.-)\n") do
		local indent, rest = string.match(line, "^(%s*)local%s+(.*)$")
		if rest and not string.match(rest, "^function%s") then
			if string.find(rest, "=", 1, true) then
				line = indent .. rest
			else
				local names, nils = {}, {}
				for n in string.gmatch(rest, "[%w_]+") do table.insert(names, n); table.insert(nils, "nil") end
				line = indent .. table.concat(names, ", ") .. " = " .. table.concat(nils, ", ")
			end
		elseif rest then
			line = indent .. rest
		end
		table.insert(out, line)
	end
	return table.concat(out, "\n")
end

local headers = {}
local function load(inst)
	local src = inst.Source
	if #src < 10 then return nil, "no source (not decompiled)" end
	local head = string.match(src, "^%s*%-%-%[*=*%[*%s*([^\n]-)%s*$") or string.match(src, "^%s*%-%-%s*([^\n]+)")
	if head then
		head = string.sub(head, 1, 60)
		headers[head] = (headers[head] or 0) + 1
	end
	local f, err = loadstring(src, inst.Name)
	if not f and string.find(tostring(err), "Out of local registers", 1, true) then
		f, err = loadstring(delocalise(src), inst.Name)
	end
	if not f then return nil, "doesn't compile: " .. tostring(err) end
	setfenv(f, setmetatable({ script = inst, shared = {} }, { __index = baseEnv }))
	local ok, r = pcall(f)
	if not ok then return nil, "errors when run: " .. tostring(r) end
	if type(r) ~= "table" then return nil, "gives back " .. type(r) .. ", not a table" end
	return r
end

-- ------------------------------------------------------------------ checks
local function path(p) return #p > 0 and table.concat(p, ".") or "(top)" end

-- numbered keys that aren't a plain 1..n list: the field names were lost
local function junkKeys(t, p, seen, out)
	if seen[t] or #out >= 3 then return end
	seen[t] = true
	local n = #t
	for k, v in pairs(t) do
		if type(k) == "number" and (k ~= math.floor(k) or k < 1 or k > n) then
			table.insert(out, string.format("numbered key [%s] at %s (field name lost)", tostring(k), path(p)))
			if #out >= 3 then return end
		end
		if type(v) == "table" then
			table.insert(p, tostring(k)); junkKeys(v, p, seen, out); table.remove(p)
		end
	end
end

local notes = {}
local function checkModList(kind, list, p, out)
	if not MOD_KINDS[kind] then table.insert(notes, "unknown change type '" .. tostring(kind) .. "' at " .. path(p)); return end
	if type(list) ~= "table" then table.insert(out, kind .. " isn't a list at " .. path(p)); return end
	for i, e in ipairs(list) do
		if type(e) ~= "table" then table.insert(out, string.format("%s[%d] isn't a table at %s", kind, i, path(p))); return end
		if type(e.indexPath) ~= "table" and type(e.indexPath) ~= "string" then
			table.insert(out, string.format("%s[%d] has no indexPath at %s", kind, i, path(p))); return
		end
		for k in pairs(e) do
			if type(k) == "string" and not MOD_FIELDS[k] then
				table.insert(out, string.format("%s[%d] has unknown field '%s' at %s", kind, i, k, path(p))); return
			end
		end
		if string.sub(kind, 1, 5) == "table" and kind ~= "tableInserters" and kind ~= "tableRemovers" and (e.valueIndex == nil or e.indexList == nil) then
			table.insert(notes, string.format("%s[%d] has no valueIndex / indexList at %s", kind, i, path(p))); return
		end
	end
end

-- every attachmentModifiers table anywhere in the module
local function checkMods(t, p, seen, out)
	if seen[t] or #out >= 3 then return end
	seen[t] = true
	for k, v in pairs(t) do
		if k == "attachmentModifiers" and type(v) == "table" then
			table.insert(p, "attachmentModifiers")
			if v[1] ~= nil then
				-- a gun's own list of operations: { "modify", slot, names, entry }
				for i, op in ipairs(v) do
					if type(op) ~= "table" or not OPS[op[1]] then
						table.insert(out, string.format("operation %d isn't modify / modifyall / modifyallexcept / modifylist at %s", i, path(p)))
						break
					end
				end
			else
				for kind, list in pairs(v) do checkModList(kind, list, p, out) end
			end
			table.remove(p)
		end
		if type(v) == "table" then
			table.insert(p, tostring(k)); checkMods(v, p, seen, out); table.remove(p)
		end
	end
end

local function checkGun(d, out)
	local g = d.damageGraph
	if type(g) ~= "table" or #g == 0 then
		table.insert(out, "no damage graph")
	else
		local last
		for i, pt in ipairs(g) do
			local extra
			for k in pairs(type(pt) == "table" and pt or {}) do
				if k ~= "damage" and k ~= "distance" then extra = k end
			end
			if type(pt) ~= "table" or type(pt.damage) ~= "number" or type(pt.distance) ~= "number" or extra then
				table.insert(out, string.format("damage graph point %d isn't { damage, distance }%s", i, extra and (" (has '" .. tostring(extra) .. "')") or ""))
				break
			end
			if last and pt.distance <= last then
				table.insert(out, string.format("damage graph distances don't go up at point %d", i)); break
			end
			last = pt.distance
		end
	end
	if type(d.recoil) ~= "table" or next(d.recoil) == nil then
		table.insert(out, "no recoil")
	else
		for grp, v in pairs(d.recoil) do
			if not RECOIL_GROUPS[grp] then table.insert(out, "unknown recoil group '" .. tostring(grp) .. "'"); break end
			if type(v) ~= "table" or type(v.x) ~= "table" or type(v.y) ~= "table" or type(v.z) ~= "table" then
				table.insert(out, "recoil group " .. grp .. " doesn't have x / y / z"); break
			end
		end
	end
	local fr = d.firerate
	if type(fr) == "table" then
		for _, x in ipairs(fr) do if type(x) ~= "number" then fr = nil break end end
		if fr and #fr == 0 then fr = nil end
	end
	if type(fr) ~= "number" and type(fr) ~= "table" then table.insert(out, "fire rate isn't a number or list of numbers") end
	if type(d.magsize) ~= "number" then table.insert(out, "mag size isn't a number") end
end

-- ------------------------------------------------------------------ run
local KINDS = { "Guns", "Attachments", "Attachment sets", "Other data" }
local passed, failed = {}, {}
for _, k in KINDS do passed[k] = {}; failed[k] = {} end

local todo, skipped = {}, 0
for _, root in ROOTS do
	local tag = root.Name == "TestContent" and " (test)" or ""
	local wdb = root:FindFirstChild("WeaponDatabase")
	for _, cls in (wdb and wdb:GetChildren() or {}) do
		for _, wf in cls:GetChildren() do
			local m = wf:FindFirstChild(wf.Name)
			if m and m:IsA("ModuleScript") then table.insert(todo, { "Guns", wf.Name .. tag, m }) end
		end
	end
	local adb = root:FindFirstChild("AttachmentDatabase")
	local cats = adb and adb:FindFirstChild("Categories")
	for _, cat in (cats and cats:GetChildren() or {}) do
		for _, af in cat:GetChildren() do
			local m = af:FindFirstChild("AttachmentData")
			if m and m:IsA("ModuleScript") then table.insert(todo, { "Attachments", af.Name .. tag, m }) end
		end
	end
	local sets = adb and adb:FindFirstChild("Sets")
	for _, folder in (sets and sets:GetChildren() or {}) do
		for _, m in folder:GetChildren() do
			if m:IsA("ModuleScript") then table.insert(todo, { "Attachment sets", m.Name .. tag, m }) end
		end
	end
	local ds = root:FindFirstChild("AttachmentDataSets")
	if ds and ds:IsA("ModuleScript") then table.insert(todo, { "Other data", "AttachmentDataSets" .. tag, ds }) end
end

print(string.format("[RecoilSim check] Checking %d scripts in %s...", #todo, game.Name))
for i, job in todo do
	local kind, name, m = job[1], job[2], job[3]
	local d, err = load(m)
	local why = {}
	local before = #notes
	if d and kind == "Guns" and d.recoil == nil and d.firerate == nil and d.magsize == nil then
		skipped += 1
		continue
	end
	if not d then
		table.insert(why, err)
	else
		junkKeys(d, {}, {}, why)
		if kind == "Guns" then checkGun(d, why) end
		checkMods(d, {}, {}, why)
	end
	for j = before + 1, #notes do notes[j] = name .. ": " .. notes[j] end
	if #why == 0 then
		table.insert(passed[kind], name)
	else
		table.insert(failed[kind], name .. ": " .. table.concat(why, "; "))
	end
	if i % 40 == 0 then task.wait() end
end

-- ------------------------------------------------------------------ report
local function printList(title, list)
	print(title)
	local line = "    "
	for _, s in list do
		if #line + #s > 1500 then print(line); line = "    " end
		line ..= s .. ", "
	end
	if line ~= "    " then print(string.sub(line, 1, -3)) end
end

print("========== RecoilSim save check: " .. game.Name .. " ==========")
local totalFail, totalPass = 0, 0
for _, k in KINDS do
	totalFail += #failed[k]; totalPass += #passed[k]
	print(string.format("%-16s %4d passed, %4d failed", k, #passed[k], #failed[k]))
end
print("---------- PASSED ----------")
for _, k in KINDS do
	if #passed[k] > 0 then printList(string.format("%s (%d):", k, #passed[k]), passed[k]) end
end
print("---------- FAILED ----------")
for _, k in KINDS do
	if #failed[k] > 0 then
		print(string.format("%s (%d):", k, #failed[k]))
		for _, s in failed[k] do warn("    " .. s) end
	end
end
if totalFail == 0 then print("    (none)") end
if #notes > 0 then
	print(string.format("---------- NOTES: in the game's own data, not failures (%d) ----------", #notes))
	for _, s in notes do print("    " .. s) end
end
print("---------- decompiler headers seen ----------")
for h, n in headers do print(string.format("    %5d  %s", n, h)) end
print("============================================================")
for _, k in KINDS do
	print(string.format("%-16s %4d passed, %4d failed", k, #passed[k], #failed[k]))
end
print(string.format("Skipped %d grenades / melee weapons (no recoil, fire rate or mag size).", skipped))
if #todo == 0 then
	warn("RESULT: nothing to check - is this the Phantom Forces place (ReplicatedStorage.Content)?")
elseif totalFail == 0 then
	print(string.format("RESULT: USABLE - all %d scripts passed. This save can update RecoilSim's test place data.", totalPass))
else
	warn(string.format("RESULT: NOT USABLE AS-IS - %d of %d scripts failed (listed above).", totalFail, totalFail + totalPass))
end
