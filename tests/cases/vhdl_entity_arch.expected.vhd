library ieee;
use ieee.std_logic_1164.all;

entity regfile is
  generic (
    DATA_W : positive := 32;
    ADDR_W : positive := 5;
    INIT   : std_logic_vector(31 downto 0) := (others => '0')
  );
  port (
    clk              : in     std_logic;
    rst_n            : in     std_logic := '1';
    raddr_a, raddr_b : in     unsigned(ADDR_W - 1 downto 0);
    rdata            : out    std_logic_vector(DATA_W - 1 downto 0);
    bidir            : inout  std_logic;
    status           : buffer std_logic
  );
end entity regfile;

architecture rtl of regfile is
  type mem_t is array (0 to 2 ** ADDR_W - 1) of std_logic_vector(DATA_W - 1 downto 0);
  type state_t is (S_IDLE, S_READ, S_WRITE);
  type pair_t is record
    a : natural;
    b : std_logic;
  end record pair_t;
  subtype byte_t is std_logic_vector(7 downto 0);
  signal   mem               : mem_t := (others => (others => '0'));
  signal   state, next_state : state_t;
  constant ZERO              : byte_t := x"00";
  alias msb : std_logic is rdata(DATA_W - 1);
  attribute ram_style : string;
  attribute ram_style of mem : signal is "block";
  component sub is
    generic (
      W : natural := 8
    );
    port (
      a : in  std_logic;
      y : out std_logic
    );
  end component;
  function parity (v : std_logic_vector) return std_logic is
    variable p : std_logic := '0';
  begin
    for i in v'range loop
      p := p xor v(i);
    end loop;
    return p;
  end function parity;
begin
  rdata <= mem(to_integer(raddr_a));
end architecture rtl;
