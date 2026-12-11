use super::catalog::{Builtin, Namespace::*, Owner::*, builtin_table};

pub(super) const IW4_COMMON: &[Builtin] = builtin_table! {
    Function Script false => [
        "abs",
        "acos",
        "ambientplay",
        "ambientstop",
        "angleclamp",
        "angleclamp180",
        "anglestoforward",
        "anglestoright",
        "anglestoup",
        "animhasnotetrack",
        "asin",
    ];
    Function Script true => [
        "assert",
        "assertex",
        "assertmsg",
    ];
    Function Script false => [
        "atan",
        "averagenormal",
        "averagepoint",
        "bullettrace",
        "bullettracepassed",
        "canspawnturret",
        "ceil",
        "clamp",
    ];
    Function Script true => ["closefile"];
    Function Script false => [
        "closer",
        "combineangles",
        "cos",
    ];
    Function Script true => ["createprintchannel"];
    Function Script false => [
        "deleteglass",
        "destroyglass",
        "distance",
        "distance2d",
        "distancesquared",
        "earthquake",
        "exp",
    ];
    Function Script true => ["fgetarg"];
    Function Script false => ["floor"];
    Function Script true => [
        "fprintfields",
        "fprintln",
        "freadln",
    ];
    Function Script false => [
        "getallvehiclenodes",
        "getangledelta",
        "getanimlength",
        "getarraykeys",
        "getbrushmodelcenter",
        "getdvar",
        "getdvarfloat",
        "getdvarint",
        "getdvarvector",
        "getent",
        "getentarray",
    ];
    Function Script true => ["getentbynum"];
    Function Script false => [
        "getfirstarraykey",
        "getglass",
        "getglassarray",
        "getglassorigin",
        "getgroundposition",
        "getmissileowner",
        "getmovedelta",
        "getnextarraykey",
        "getnorthyaw",
        "getnotetracktimes",
        "getnumparts",
        "getnumvehicles",
        "getpartname",
        "getsubstr",
        "gettime",
        "getvehiclenode",
        "getvehiclenodearray",
        "getweaponarray",
        "getweaponflashtagname",
        "getweaponhidetags",
        "getweaponmodel",
        "glassradiusdamage",
        "int",
        "iprintln",
        "iprintlnbold",
        "isalive",
        "isdefined",
        "isexplosivedamagemod",
        "isglassdestroyed",
        "isplayer",
        "isspawner",
        "issplitscreen",
        "isstring",
        "issubstr",
        "isweaponcliponly",
        "isweapondetonationtimed",
        "length",
        "lengthsquared",
    ];
    Function Script true => ["line"];
    Function Script false => [
        "loadfx",
        "log",
        "logstring",
        "magicbullet",
        "max",
        "min",
        "missile_createattractorent",
        "missile_createattractororigin",
        "missile_createrepulsorent",
        "missile_createrepulsororigin",
        "missile_deleteattractor",
        "musicplay",
        "musicstop",
        "newclienthudelem",
        "newhudelem",
        "objective_add",
        "objective_current",
        "objective_delete",
        "objective_icon",
        "objective_onentity",
        "objective_position",
        "objective_state",
    ];
    Function Script true => ["openfile"];
    Function Script false => [
        "physicsexplosioncylinder",
        "physicsexplosionsphere",
        "physicsjitter",
        "physicsjolt",
        "physicstrace",
        "playerphysicstrace",
        "playfx",
        "playfxontag",
        "playfxontagforclients",
        "playloopedfx",
        "playrumblelooponposition",
        "playrumbleonposition",
        "pointonsegmentnearesttopoint",
        "precacheitem",
        "precachelocationselector",
        "precachemenu",
        "precachemodel",
        "precacherumble",
        "precacheshader",
        "precacheshellshock",
        "precachestring",
        "precacheturret",
        "precachevehicle",
    ];
    Function Script true => [
        "print",
        "print3d",
        "println",
    ];
    Function Script false => [
        "radiusdamage",
        "randomfloat",
        "randomfloatrange",
        "randomint",
        "randomintrange",
        "resettimeout",
    ];
    Function Script true => ["setdevdvar", "setdevdvarifuninitialized"];
    Function Script false => [
        "setdvar",
        "setdvarifuninitialized",
        "setexpfog",
        "setminimap",
        "setnorthyaw",
        "setplayerignoreradiusdamage",
    ];
    Function Script true => ["setprintchannel"];
    Function Script false => [
        "setslowmotion",
        "setthermalbodymaterial",
        "sighttracepassed",
        "sin",
        "sortbydistance",
        "soundexists",
        "soundfade",
        "spawn",
        "spawnfx",
        "spawnstruct",
        "spawnturret",
        "spawnvehicle",
        "sqrt",
        "squared",
        "stopallrumbles",
        "stopfxontag",
        "strtok",
        "tablelookup",
        "tablelookupbyrow",
        "tablelookupistring",
        "tablelookupistringbyrow",
        "tablelookuprownum",
        "tan",
        "tolower",
        "transformmove",
        "triggerfx",
        "vectordot",
        "vectorfromlinetopoint",
        "vectorlerp",
        "vectornormalize",
        "vectortoangles",
        "vectortoyaw",
        "vehicle_getarray",
        "vehicle_getspawnerarray",
        "visionsetmissilecam",
        "visionsetnaked",
        "visionsetnight",
        "visionsetpain",
        "visionsetthermal",
        "weaponaltweaponname",
        "weaponburstcount",
        "weaponclass",
        "weaponclipsize",
        "weaponfiretime",
        "weaponhasthermalscope",
        "weaponinheritsperks",
        "weaponinventorytype",
        "weaponisauto",
        "weaponisboltaction",
        "weaponissemiauto",
        "weaponmaxammo",
        "weaponstartammo",
        "weapontype",
    ];
    Method ScriptMover false => [
        "addpitch",
        "addroll",
        "addyaw",
    ];
    Method Player false => [
        "adsbuttonpressed",
        "allowads",
        "allowjump",
        "allowsprint",
    ];
    Method Entity false => ["alternatescenecameralinkto", "alternatescenecameraunlink"];
    Method Player false => ["anyammoforweaponmodes"];
    Method Entity false => ["attach"];
    Method Vehicle false => ["attachpath"];
    Method Entity false => ["attachshieldmodel"];
    Method Player false => ["attackbuttonpressed", "beginlocationselection"];
    Method Entity false => ["cameralinkto", "cameraunlink"];
    Method Player false => ["canmantle", "canplayerplacesentry"];
    Method HudElem false => [
        "changefontscaleovertime",
        "clearalltextafterhudelem",
        "cleartargetent",
    ];
    Method Entity false => ["cleartargetentity"];
    Method ScriptMover false => ["clonebrushmodeltoscriptmodel"];
    Method Player false => ["closemenu", "closepopupmenu"];
    Method Entity false => [
        "controlslinkto",
        "controlsunlink",
        "damageconetrace",
    ];
    Method Player false => ["deactivatechannelvolumes", "deactivatereverb"];
    Method Entity false => ["delete"];
    Method HudElem false => ["destroy"];
    Method Entity false => [
        "detach",
        "detachall",
        "detachshieldmodel",
        "detonate",
        "disableaimassist",
        "disablegrenadetouchdamage",
    ];
    Method Player false => [
        "disableoffhandweapons",
        "disableusability",
        "disableweapons",
        "disableweaponswitch",
    ];
    Method Entity false => [
        "enableaimassist",
        "enablegrenadetouchdamage",
        "enablelinkto",
    ];
    Method Player false => [
        "enableoffhandweapons",
        "enableusability",
        "enableweapons",
        "enableweaponswitch",
        "endlocationselection",
    ];
    Method Entity false => ["fadeoutshellshock"];
    Method HudElem false => ["fadeovertime"];
    Method Player false => ["forcemantle"];
    Method Entity false => ["forceusehintoff", "forceusehinton"];
    Method Player false => ["fragbuttonpressed"];
    Method Vehicle false => ["freevehicle"];
    Method Player false => ["freezecontrols"];
    Method Entity false => [
        "getammocount",
        "getattachignorecollision",
        "getattachmodelname",
    ];
    Method Vehicle false => ["getattachpos"];
    Method Entity false => [
        "getattachsize",
        "getattachtagname",
        "getbarrelspinrate",
    ];
    Method Player false => [
        "getcurrentoffhand",
        "getcurrentprimaryweapon",
        "getcurrentweapon",
        "getcurrentweaponclipammo",
    ];
    Method Entity false => ["getentitynumber", "geteye"];
    Method Player false => ["getfractionmaxammo", "getfractionstartammo"];
    Method Vehicle false => ["getgoalspeedmph"];
    Method Entity false => [
        "getlightintensity",
        "getlocalplayerprofiledata",
        "getmode",
        "getmotiontrackervisible",
        "getnormalhealth",
    ];
    Method Player false => [
        "getnormalizedmovement",
        "getoffhandprimaryclass",
        "getoffhandsecondaryclass",
    ];
    Method Entity false => ["getorigin"];
    Method Player false => ["getplayerangles", "getplayerknifemodel"];
    Method Entity false => ["getplayersetting"];
    Method Player false => ["getplayerviewheight", "getplayerweaponmodel"];
    Method Entity false => [
        "getpointinbounds",
        "getstance",
        "gettagangles",
        "gettagorigin",
        "getturretowner",
        "getturrettarget",
    ];
    Method Vehicle false => ["getvehicleowner"];
    Method Player false => [
        "getvelocity",
        "getviewmodel",
        "getweaponammoclip",
        "getweaponammostock",
    ];
    Method Entity false => ["getweaponhudiconoverride"];
    Method Player false => [
        "getweaponslist",
        "getweaponslistall",
        "getweaponslistexclusives",
        "getweaponslistitems",
        "getweaponslistoffhands",
        "getweaponslistprimaries",
    ];
    Method Vehicle false => ["getwheelsurface"];
    Method Player false => [
        "givemaxammo",
        "givestartammo",
        "giveweapon",
        "hasweapon",
    ];
    Method Entity false => [
        "hide",
        "hideallparts",
        "hidepart",
        "hidepart_allinstances",
    ];
    Method Player false => ["isdualwielding"];
    Method Entity false => ["isfiringturret", "islinked"];
    Method Player false => ["ismantling", "isonground"];
    Method Entity false => ["isragdoll"];
    Method Player false => ["isreloading", "isswitchingweapon"];
    Method Entity false => ["istouching"];
    Method Vehicle false => ["isturretready"];
    Method Player false => ["isusingturret"];
    Method Entity false => ["itemweaponsetammo"];
    Method Vehicle false => ["joltbody"];
    Method Entity false => [
        "laseraltviewoff",
        "laseraltviewon",
        "laseroff",
        "laseron",
        "lerpviewangleclamp",
        "linkto",
        "linktoblendtotag",
        "localtoworldcoords",
        "logstring",
        "makehard",
        "makesoft",
        "maketurretinoperable",
        "maketurretoperable",
        "maketurretsolid",
        "makeunusable",
        "makeusable",
    ];
    Method Player false => ["meleebuttonpressed"];
    Method Entity false => [
        "missile_cleartarget",
        "missile_setflightmodedirect",
        "missile_setflightmodetop",
        "missile_settargetent",
        "missile_settargetpos",
    ];
    Method ScriptMover false => ["movegravity"];
    Method HudElem false => ["moveovertime"];
    Method Entity false => ["moveshieldmodel"];
    Method ScriptMover false => [
        "moveslide",
        "moveto",
        "movex",
        "movey",
        "movez",
    ];
    Method Player false => ["notifyonplayercommand"];
    Method ScriptMover false => ["notsolid"];
    Method Player false => [
        "openmenu",
        "openpopupmenu",
        "openpopupmenunomouse",
    ];
    Method ScriptMover false => ["physicslaunchclient", "physicslaunchserver"];
    Method Player false => [
        "player_recoilscaleoff",
        "player_recoilscaleon",
        "playerads",
    ];
    Method Entity false => [
        "playerlinkedoffsetdisable",
        "playerlinkedoffsetenable",
        "playerlinkto",
        "playerlinktoabsolute",
        "playerlinktoblend",
        "playerlinktodelta",
        "playerlinkweaponviewtodelta",
    ];
    Method Player false => ["playfx", "playlocalsound"];
    Method Entity false => [
        "playloopsound",
        "playrumblelooponentity",
        "playrumbleonentity",
        "playsound",
        "playsoundasmaster",
        "radarjamoff",
        "radarjamon",
        "radiusdamage",
        "remotecamerasoundscapeoff",
        "remotecamerasoundscapeon",
    ];
    Method HudElem false => ["reset"];
    Method Player false => ["resetspreadoverride"];
    Method Entity false => ["restoredefaultdroppitch"];
    Method ScriptMover false => [
        "rotatepitch",
        "rotateroll",
        "rotateto",
        "rotatevelocity",
        "rotateyaw",
    ];
    Method HudElem false => ["scaleovertime"];
    Method Player false => ["secondaryoffhandbuttonpressed"];
    Method Vehicle false => ["setacceleration"];
    Method Player false => ["setactionslot"];
    Method Entity false => ["setaispread", "setautorotationdelay"];
    Method Player false => ["setblurforplayer"];
    Method Entity false => ["setbottomarc"];
    Method ScriptMover false => ["setcandamage", "setcanradiusdamage"];
    Method Player false => [
        "setchannelvolumes",
        "setclientdvar",
        "setclientdvars",
    ];
    Method HudElem false => ["setclock", "setclockup"];
    Method Entity false => [
        "setcontents",
        "setconvergencetime",
        "setcursorhint",
    ];
    Method Vehicle false => ["setdeceleration"];
    Method Entity false => [
        "setdefaultdroppitch",
        "setdepthoffield",
        "setempjammed",
        "sethintstring",
    ];
    Method Vehicle false => ["setjitterparams"];
    Method Entity false => [
        "setleftarc",
        "setlightintensity",
        "setlocalplayerprofiledata",
        "setmode",
        "setmodel",
        "setmotionblurmovescale",
        "setmotionblurturnscale",
        "setmotionblurzoomscale",
        "setmotiontrackervisible",
        "setmovespeedscale",
        "setnormalhealth",
    ];
    Method Player false => [
        "setoffhandprimaryclass",
        "setoffhandsecondaryclass",
        "setorigin",
        "setplayerangles",
    ];
    Method HudElem false => ["setplayernamestring"];
    Method Entity false => ["setplayerspread"];
    Method HudElem false => ["setpulsefx"];
    Method Player false => ["setrearviewrenderenabled", "setreverb"];
    Method Entity false => [
        "setrightarc",
        "setsentrycarried",
        "setsentryowner",
    ];
    Method HudElem false => ["setshader"];
    Method Player false => ["setspreadoverride"];
    Method Entity false => [
        "setstablemissile",
        "setstance",
        "setsuppressiontime",
    ];
    Method Vehicle false => ["setswitchnode"];
    Method HudElem false => ["settargetent"];
    Method Entity false => ["settargetentity"];
    Method HudElem false => [
        "settenthstimer",
        "settenthstimerstatic",
        "settenthstimerup",
        "settext",
        "settimer",
        "settimerstatic",
        "settimerup",
    ];
    Method Entity false => [
        "settoparc",
        "setturretaccuracy",
        "setturretminimapvisible",
        "setturretmodechangewait",
        "setturretteam",
    ];
    Method HudElem false => ["setvalue"];
    Method Vehicle false => ["setvehiclelookattext"];
    Method Player false => ["setvelocity", "setviewmodel"];
    Method Entity false => ["setviewmodeldepthoffield"];
    Method Vehicle false => ["setwaitspeed"];
    Method Entity false => ["setwatersheeting"];
    Method HudElem false => [
        "setwaypoint",
        "setwaypointedgestyle_rotatingicon",
        "setwaypointedgestyle_secondaryarrow",
        "setwaypointiconoffscreenonly",
    ];
    Method Player false => ["setweaponammoclip", "setweaponammostock"];
    Method Entity false => [
        "setweaponhudiconoverride",
        "shellshock",
        "shootturret",
        "show",
        "showallparts",
        "showpart",
        "sightconetrace",
    ];
    Method ScriptMover false => ["solid"];
    Method Entity false => ["startbarrelspin", "startfiring"];
    Method Vehicle false => ["startpath"];
    Method Entity false => [
        "startragdoll",
        "stopbarrelspin",
        "stopfiring",
    ];
    Method Player false => ["stoplocalsound"];
    Method Entity false => ["stoploopsound"];
    Method ScriptMover false => ["stopmoveslide"];
    Method Entity false => [
        "stoprumble",
        "stopshellshock",
        "stopsounds",
        "stunplayer",
    ];
    Method Player false => [
        "switchtooffhand",
        "switchtoweapon",
        "switchtoweaponimmediate",
        "takeallweapons",
        "takeweapon",
    ];
    Method Entity false => [
        "thermalvisionfofoverlayoff",
        "thermalvisionfofoverlayon",
        "thermalvisionoff",
        "thermalvisionon",
        "transfermarkstonewscriptmodel",
        "turretfiredisable",
        "turretfireenable",
        "unlink",
    ];
    Method Player false => ["usebuttonpressed"];
    Method Entity false => ["useby", "usetriggerrequirelookat"];
    Method Vehicle false => [
        "vehicle_canturrettargetpoint",
        "vehicle_dospawn",
        "vehicle_getbodyvelocity",
        "vehicle_getsteering",
        "vehicle_getthrottle",
        "vehicle_getvelocity",
        "vehicle_isphysveh",
        "vehicle_rotateyaw",
        "vehicle_setspeedimmediate",
        "vehicle_teleport",
        "vehicle_turnengineoff",
        "vehicle_turnengineon",
        "vehicledriveto",
        "vehphys_crash",
        "vehphys_disablecrashing",
        "vehphys_enablecrashing",
        "vehphys_launch",
        "vehphys_setconveyorbelt",
        "vehphys_setspeed",
    ];
    Method ScriptMover false => ["vibrate"];
    Method Entity false => ["viewkick"];
    Method Player false => [
        "visionsetmissilecamforplayer",
        "visionsetnakedforplayer",
        "visionsetnightforplayer",
        "visionsetpainforplayer",
        "visionsetthermalforplayer",
        "weaponlockfinalize",
        "weaponlockfree",
        "weaponlocknoclearance",
        "weaponlockstart",
        "weaponlocktargettooclose",
    ];
    Method Entity false => ["willneverchange", "worldpointinreticle_circle"];
};

pub(super) const IW4_MP_ONLY: &[Builtin] = builtin_table! {
    Function Script false => [
        "addtestclient",
        "allclientsprint",
        "announcement",
        "blockteamradar",
        "canspawn",
        "clearmatchdata",
        "clientannouncement",
        "clientprint",
        "endlobby",
        "endparty",
        "exitlevel",
        "getassignedteam",
        "getbuildnumber",
        "getbuildversion",
        "getclientmatchdata",
        "getmapcustom",
        "getmatchdata",
        "getstarttime",
        "getsystemtime",
        "getteamplayersalive",
        "getteamradar",
        "getteamscore",
        "grenadeexplosioneffect",
        "isplayernumber",
        "isteamradarblocked",
        "isvalidgametype",
        "kick",
        "logprint",
        "makedvarserverinfo",
        "map_restart",
        "mapexists",
        "matchend",
        "newteamhudelem",
        "obituary",
        "objective_team",
        "playsoundatpos",
        "positionwouldtelefrag",
        "precachefxteamthermal",
        "precacheheadicon",
        "precacheleaderboards",
        "precacheminimapicon",
        "precachempanim",
        "precachestatusicon",
        "quitlobby",
        "quitparty",
        "searchforonlinegames",
        "sendclientmatchdata",
        "sendmatchdata",
        "sendranks",
        "setac130ambience",
        "setarchive",
        "setclientmatchdata",
        "setclientmatchdatadef",
        "setclientnamemode",
        "setgameendtime",
        "setmapcenter",
        "setmatchdata",
        "setmatchdatadef",
        "setplayerteamrank",
        "setteamradar",
        "setteamscore",
        "setwinningplayer",
        "setwinningteam",
        "spawnhelicopter",
        "spawnplane",
        "spawnsighttrace",
        "startparty",
        "startprivatematch",
        "unblockteamradar",
        "updateclientnames",
        "updateskill",
        "worldentnumber",
    ];
    Method PlayerCommand false => ["allowspectateteam", "buttonpressed"];
    Method Helicopter false => ["cleargoalyaw", "clearlookatent"];
    Method Player false => ["clearperks"];
    Method Helicopter false => ["cleartargetyaw", "clearturrettarget"];
    Method Entity false => ["clientclaimtrigger", "clientreleasetrigger"];
    Method PlayerCommand false => ["cloneplayer", "closeingamemenu"];
    Method Entity false => ["createlootmail", "disableplayeruse"];
    Method PlayerCommand false => ["dropitem", "dropscavengerbag"];
    Method Entity false => ["enableplayeruse"];
    Method PlayerCommand false => ["finishplayerdamage"];
    Method Helicopter false => ["fireweapon", "freehelicopter"];
    Method Entity false => ["getcorpseanim"];
    Method PlayerCommand false => ["getguid"];
    Method Entity false => [
        "getplayerdata",
        "getrandomloot",
        "getrestedtime",
    ];
    Method PlayerCommand false => [
        "getspectatingplayer",
        "getthirdpersoncrosshairoffset",
        "getxuid",
    ];
    Method Player false => ["hasperk"];
    Method PlayerCommand false => [
        "iprintln",
        "iprintlnbold",
        "ishost",
    ];
    Method Entity false => ["isitemunlocked", "isonladder"];
    Method PlayerCommand false => ["istalking"];
    Method Entity false => ["isusingonlinedataoffline"];
    Method PlayerCommand false => [
        "kc_regweaponforfxremoval",
        "laststandrevive",
        "pingplayer",
    ];
    Method Entity false => [
        "placespawnpoint",
        "playerforcedeathanim",
        "playerhide",
        "playsoundtoplayer",
        "playsoundtoteam",
    ];
    Method PlayerCommand false => ["predictstreampos"];
    Method Entity false => ["releaseclaimedtrigger"];
    Method Helicopter false => ["resumespeed"];
    Method PlayerCommand false => ["sayall", "sayteam"];
    Method ScriptMover false => ["scriptmodelclearanim", "scriptmodelplayanim"];
    Method Entity false => ["sendleaderboards"];
    Method Helicopter false => ["setairresistance"];
    Method Entity false => ["damagepiece", "piecestage"];
    Method PlayerCommand false => [
        "setcarddisplayslot",
        "setcardicon",
        "setcardnameplate",
        "setcardtitle",
    ];
    Method Helicopter false => ["setdamagestage"];
    Method PlayerCommand false => ["setentertime"];
    Method Helicopter false => [
        "setgoalyaw",
        "sethoverparams",
        "setlookatent",
        "setmaxpitchroll",
        "setneargoalnotifydist",
    ];
    Method Player false => ["setperk"];
    Method Entity false => ["setplayerdata"];
    Method PlayerCommand false => [
        "setrank",
        "setspawnweapon",
        "setspectatedefaults",
    ];
    Method Helicopter false => ["settargetyaw"];
    Method Entity false => ["setteamfortrigger"];
    Method Helicopter false => [
        "setturningability",
        "setturrettargetent",
        "setturrettargetvec",
        "setvehgoalpos",
        "setvehicleteam",
        "setvehweapon",
        "setyawspeed",
    ];
    Method PlayerCommand false => ["showhudsplash", "showscoreboard"];
    Method Entity false => ["showtoplayer"];
    Method PlayerCommand false => ["spawn"];
    Method Entity false => ["startac130", "stopac130"];
    Method PlayerCommand false => ["suicide"];
    Method Player false => ["unsetperk"];
    Method PlayerCommand false => ["updatedmscores", "updatescores"];
    Method Vehicle false => ["vehicle_finishdamage"];
    Method Helicopter false => [
        "vehicle_getspeed",
        "vehicle_setspeed",
        "vehicleturretcontroloff",
        "vehicleturretcontrolon",
    ];
};
