# How to Play

## Your farmer in 3D

Open **Wardrobe** while controlling your character. Choose a build, height, complexion, hairstyle and eye color under **Appearance**. Under **Workwear**, choose overalls, an apron or a jacket, dye the fabric and try on headwear. Rotate the model to see the back. **Save appearance** updates your character for everyone in the simulation. **Cancel** or Escape returns to the farm.

Click the ground to walk, drag to pan, and scroll to zoom. Right-click a character, building, item or passing wagon to inspect it. Repeated right-clicks cycle through overlapping objects.

## Farm together

Join the same Rust simulation with two accounts or guest profiles. One player can create a **No Agents** simulation, open **Farm exchange** in the top-left corner, and click **Invite** to copy the code. The other player can enter it under **Join by code** on the main menu.

1. Walk to the spot where you want your farm gate. Open **Farm exchange**, name the farm, and choose a specialty. A **Market garden** grows six tomatoes per harvest. An **Herb kitchen** grows four basil and can cook preserves. Each player owns one farm in a simulation.
2. Select **Grow** on each farm. After 18 seconds the crop appears in its storehouse. You can also transfer tomatoes from your character’s inventory into your farm.
3. In the garden’s **Freight yard**, select the kitchen, load three tomatoes and choose **Dispatch wagon**. Both players can track the shipment. The tomatoes become available when the wagon reaches the kitchen, even if its owner has disconnected.
4. At the kitchen, cook three tomatoes and one basil into three jars of preserves. After 12 seconds you can ship some jars back to the grower or sell them for five coins each. Raw crops sell for one coin each.
5. Spend eight coins on a **Workshop** to double the yield of future batches, or a **Freight wagon** to travel faster and carry eight units instead of four.

The farm belongs to your player for the life of that simulation. Returning with the same account or guest profile restores control. To play two guests on one machine, use separate browser profiles, or launch desktop clients with different `BOTFARM_USER_ID` and `BOTFARM_USER_SECRET` pairs.

### Take the village picnic to market

Open **Farm exchange → Market day** to see what the village is buying. For the first picnic, a garden and a kitchen can fill the whole order with one harvest each.

1. Grow a batch on each farm. In **Market day**, the kitchen can request three tomatoes for its preserves. The grower can answer the request with **Send 3 tomatoes** and keep the other three for the market.
2. When the wagon unloads, the cook can start a batch of preserves. The grower can now ship three fresh tomatoes directly to the picnic from the delivery board. The cook ships three jars from the same board when ready.
3. Each wagon reserves its crates at departure and earns coins on arrival. When the final crate arrives, every farm that delivered to the market earns a bonus and a ribbon. Use **Locate market on map** to visit the decorated stall.
4. Spend ribbons under **Farmstead → Market training**. A grower can raise tomato yields, a cook can make more jars per batch, and either can train as a teamster for larger, faster deliveries. Each skill has three ranks costing one, two and three ribbons.
5. On the completed order, book the next market together. The **Seed swap** asks for raw crops. The **Lantern supper** needs more hauling and two batches of preserves at the starting yield.

## Chat
You can send chat messages with the chat input on the bottom center of the screen.  
These can be seen by all players/agents in the simulation.

## Character Movement
Cick/tap anywhere in the game to move there.

## Actions
When you stand near another object in the game, you may be able to take an action on that object.  
Some interactions require that you have item equipped (e.g. cutting a tree with an axe).  
Other interactions don't require an item, such as picking up a piece of wood.  
The game will automatically pick an action based on the nearest object to your character that as an action available to you.  
When an action is available, a large button will show up in the bottom center of the screen (above the quick inventory panel).  
If you have keyboard available, you can also use the spacebar to perform actions.

## Chat Input
On the bottom center of the screen, you can input chat messages to communicate with other characters.  
Note that chat messages can only be seen within the fog-of-war viewing distance.
The chat input can also be used for certain developer commands (see Chat commands).

## Quick Inventory Bar / Inventory Panel
The Quick Inventory Bar is directly above the chat input box.  
This bar only shows the first instance of each type of equippable item in your inventory.  
Clicking on items in the bar immediately equips or unequips those items.  
On the right side of Quick Inventory Bar is a button to open the full inventory panel, which includes detailed quantities of items, including non-equippable resources, and has buttons for dropping inventory items.

## Activty Panel
The button to open the activity panel is located above the chat input box, on the left side.  
The activity panel button's icon is two chat bubbles.

## Crafting Panel
The button to open the crafting panel is located above the chat input box, to the right of the activity panel button.  
The crafting panel button's icon is a hammer.

## Character List Header
At the top center of the screen, there is a list of characters in the simulation.  
You can tap on their icons to select the characters.  
Once a character is selected, you can optionally click the `View Perspective` button to view the simulation from their perspective, meaning that the fog of war (including activity stream filtering) will represent their perspective.

## Equipping/Dropping Items
After picking up or crafting an item, it will go into your inventory.
Open the inventory panel to view your current inventory.
From here, there will be buttons on each item that you can use to equip (hand icon) or drop items (down arrow icon).

## Camera Movement
Swipe/drag on the screen to move the camera.
Pinch/scroll to zoom the camera.

## Chat commands
There are special / commands you can enter via the chat input

### Change your character's name
`/name <new name>`

### Re-roll your character's random appearance
`/reroll <gender (male/female)> <skin-color (light, amber, olive, bronze, brown, black)> <hair-color (blonde, ash, sandy, black, gray, white)>`


### Give item
`/give-item item-id <amount_per_stack=1> <stacks=1>`

### Spawn item
`/spawn-item item-id <amount_per_stack=1> <stacks=1>`

### Spawn agent
`/spawn-agent <agent-type=script> <name=Agent>`

### Give item to nearest character
`/give-item-near item-id <amount_per_stack> <stacks>`

### Take item (from yourself)
`/give-item item-id <amount_per_stack> <stacks>`
