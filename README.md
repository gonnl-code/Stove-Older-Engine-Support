# <img src="assets/pot.ico" width="50" /> `Stove with Older Engine Support` - `FORKED FROM STOVE`

<h1 align="center"><img width=900 src=assets/showcase.png></h1>

# Features
- Visualise maps as they would be in-game
- Edit actor properties and transforms
- Duplicate and delete actors

# Added features (in development)
- Support for older ue4 versions (still being adjusted and fixed) (4.0-4.13)

- More actor loading
- Matinee editing
- Lighting loading
- Custom menu for easier actor adding
  
<details>
<summary><h1>roadmap</h1></summary>

### basic functionality
- [x] save and open unreal map files of any version
- [x] display a selectable list of actors
- [x] allow editing all of an actor's transforms
- [x] render each actor as a cube/sprite in a 3d scene
- [x] walk around the scene with an unreal-editor-style camera
- [x] duplicate actors in the same map
- [x] transplant actors from a different map
- [x] edit the properties of actors and their components
### convenience
- [ ] undo and redo
- [x] actor deletion
- [x] move actors in the viewport
- [x] searching
### advanced functionality
- [ ] insert default values (properties left as default are cut from the map)
- [ ] delete excess exports left after actor removal
- [x] duplicate and transplant all actor types (not sure why some don't work)
### aesthetic
- [x] load assets from pak folders
- [x] retrieve and display static meshes
- [ ] retrieve and display skeletal meshes
- [ ] get meshes for all types of actor
- [x] retrieve and display textures
- [ ] parse materials properly
- [x] discord RPC (show your internet friends what you're doing)
</details>

# Credits
- [bananaturtlesandswich](https://github.com/bananaturtlesandwich) For the original Stove source code
- [atenfyr](https://github.com/atenfyr) for creating the extensive [UAssetAPI](https://github.com/atenfyr/UAssetAPI) which made this possible
- [localcc](https://github.com/localcc) for rewriting it as [unreal_asset](https://github.com/AstroTechies/unrealmodding/tree/main/unreal_asset), allowing to program this in rust
- [LongerWarrior](https://github.com/LongerWarrior) for pointing out everything the original dev was missing in the actor duplication code
